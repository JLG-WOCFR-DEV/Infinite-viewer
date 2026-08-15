//! Versioned, bounded native file identifiers for catalogue reconciliation.
//!
//! A file identifier is an observation supplied by a filesystem. It can help correlate a rename
//! or a hard link, but it is not a permanent asset identifier: filesystems may reuse identifiers
//! after deletion and some filesystems do not expose them at all.

use std::fmt;
use std::io;
use std::path::Path;

const MAGIC: &[u8; 4] = b"IVFI";
const VERSION: u8 = 1;
const UNIX_PLATFORM: u8 = 1;
const WINDOWS_PLATFORM: u8 = 2;
const FLAGS: u8 = 0;
const RESERVED: u8 = 0;
const HEADER_LEN: usize = 12;
const UNIX_PAYLOAD_LEN: usize = 16;
const WINDOWS_PAYLOAD_LEN: usize = 24;

/// Maximum accepted IVFI BLOB size.
pub const MAX_NATIVE_FILE_ID_BLOB_LEN: usize = HEADER_LEN + WINDOWS_PAYLOAD_LEN;

/// The operating-system family that produced a native file identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeFileIdPlatform {
    /// A Unix `(device, inode)` pair.
    Unix,
    /// A Windows `(volume serial, 128-bit file ID)` pair.
    Windows,
}

/// Decoded platform fields carried by an IVFI/v1 key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeFileIdParts {
    /// Values returned by Unix `stat` metadata.
    Unix {
        /// Device containing the file.
        device: u64,
        /// Inode number on that device.
        inode: u64,
    },
    /// Values returned by Windows `FILE_ID_INFO`.
    Windows {
        /// Serial number of the containing volume.
        volume_serial: u64,
        /// Filesystem-provided 128-bit file identifier.
        file_id: [u8; 16],
    },
}

/// A canonical IVFI/v1 BLOB.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeFileIdKey {
    blob: Box<[u8]>,
}

impl fmt::Debug for NativeFileIdKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeFileIdKey")
            .field("platform", &self.platform())
            .finish_non_exhaustive()
    }
}

/// Strict IVFI/v1 decoding or construction failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeFileIdKeyError {
    /// The BLOB is shorter or longer than its declared canonical size.
    InvalidLength,
    /// The BLOB does not begin with the IVFI magic bytes.
    InvalidMagic,
    /// The IVFI version is not supported.
    UnsupportedVersion,
    /// The platform discriminator is unknown.
    UnsupportedPlatform,
    /// Reserved header bits are non-zero.
    NonCanonicalHeader,
    /// The payload length does not match its platform's v1 layout.
    InvalidPayloadLength,
    /// Windows reported the documented all-zero unsupported file identifier.
    ZeroWindowsFileId,
}

impl fmt::Display for NativeFileIdKeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidLength => "native file ID BLOB has an invalid length",
            Self::InvalidMagic => "native file ID BLOB has invalid magic bytes",
            Self::UnsupportedVersion => "native file ID BLOB version is unsupported",
            Self::UnsupportedPlatform => "native file ID BLOB platform is unsupported",
            Self::NonCanonicalHeader => "native file ID BLOB header is not canonical",
            Self::InvalidPayloadLength => "native file ID BLOB payload length is invalid",
            Self::ZeroWindowsFileId => "Windows file ID is all zero and therefore unsupported",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for NativeFileIdKeyError {}

impl NativeFileIdKey {
    /// Constructs a canonical IVFI/v1 key from platform fields.
    ///
    /// # Errors
    ///
    /// Returns [`NativeFileIdKeyError::ZeroWindowsFileId`] for the all-zero Windows value that
    /// denotes an unsupported identifier.
    pub fn from_parts(parts: NativeFileIdParts) -> Result<Self, NativeFileIdKeyError> {
        let (platform, payload) = match parts {
            NativeFileIdParts::Unix { device, inode } => {
                let mut payload = Vec::with_capacity(UNIX_PAYLOAD_LEN);
                payload.extend_from_slice(&device.to_le_bytes());
                payload.extend_from_slice(&inode.to_le_bytes());
                (UNIX_PLATFORM, payload)
            }
            NativeFileIdParts::Windows {
                volume_serial,
                file_id,
            } => {
                if file_id.iter().all(|byte| *byte == 0) {
                    return Err(NativeFileIdKeyError::ZeroWindowsFileId);
                }
                let mut payload = Vec::with_capacity(WINDOWS_PAYLOAD_LEN);
                payload.extend_from_slice(&volume_serial.to_le_bytes());
                payload.extend_from_slice(&file_id);
                (WINDOWS_PLATFORM, payload)
            }
        };
        let payload_len = u32::try_from(payload.len()).map_err(|_| NativeFileIdKeyError::InvalidLength)?;
        let mut blob = Vec::with_capacity(HEADER_LEN + payload.len());
        blob.extend_from_slice(MAGIC);
        blob.push(VERSION);
        blob.push(platform);
        blob.push(FLAGS);
        blob.push(RESERVED);
        blob.extend_from_slice(&payload_len.to_le_bytes());
        blob.extend_from_slice(&payload);
        Ok(Self {
            blob: blob.into_boxed_slice(),
        })
    }

    /// Strictly decodes a canonical IVFI/v1 BLOB.
    ///
    /// # Errors
    ///
    /// Returns [`NativeFileIdKeyError`] for unknown, malformed, unbounded, or non-canonical input.
    pub fn try_from_blob(blob: &[u8]) -> Result<Self, NativeFileIdKeyError> {
        if blob.len() < HEADER_LEN || blob.len() > MAX_NATIVE_FILE_ID_BLOB_LEN {
            return Err(NativeFileIdKeyError::InvalidLength);
        }
        if blob.get(..MAGIC.len()) != Some(MAGIC.as_slice()) {
            return Err(NativeFileIdKeyError::InvalidMagic);
        }
        if blob[4] != VERSION {
            return Err(NativeFileIdKeyError::UnsupportedVersion);
        }
        if blob[6] != FLAGS || blob[7] != RESERVED {
            return Err(NativeFileIdKeyError::NonCanonicalHeader);
        }
        let declared_payload_len = u32::from_le_bytes(
            blob[8..12]
                .try_into()
                .map_err(|_| NativeFileIdKeyError::InvalidLength)?,
        );
        let declared_payload_len =
            usize::try_from(declared_payload_len).map_err(|_| NativeFileIdKeyError::InvalidLength)?;
        if declared_payload_len != blob.len() - HEADER_LEN {
            return Err(NativeFileIdKeyError::InvalidLength);
        }
        let expected_payload_len = match blob[5] {
            UNIX_PLATFORM => UNIX_PAYLOAD_LEN,
            WINDOWS_PLATFORM => WINDOWS_PAYLOAD_LEN,
            _ => return Err(NativeFileIdKeyError::UnsupportedPlatform),
        };
        if declared_payload_len != expected_payload_len {
            return Err(NativeFileIdKeyError::InvalidPayloadLength);
        }
        if blob[5] == WINDOWS_PLATFORM && blob[HEADER_LEN + 8..].iter().all(|byte| *byte == 0) {
            return Err(NativeFileIdKeyError::ZeroWindowsFileId);
        }
        Ok(Self {
            blob: Box::from(blob),
        })
    }

    /// Returns the canonical bytes intended for a `SQLite` `BLOB`.
    #[must_use]
    pub fn as_blob(&self) -> &[u8] {
        &self.blob
    }

    /// Returns the platform encoded by this key.
    #[must_use]
    pub fn platform(&self) -> NativeFileIdPlatform {
        if self.blob[5] == UNIX_PLATFORM {
            NativeFileIdPlatform::Unix
        } else {
            NativeFileIdPlatform::Windows
        }
    }

    /// Decodes the platform fields from this already-validated key.
    #[must_use]
    pub fn parts(&self) -> NativeFileIdParts {
        let payload = &self.blob[HEADER_LEN..];
        let mut serial_or_device = [0_u8; 8];
        serial_or_device.copy_from_slice(&payload[..8]);
        if self.platform() == NativeFileIdPlatform::Unix {
            let mut inode = [0_u8; 8];
            inode.copy_from_slice(&payload[8..16]);
            NativeFileIdParts::Unix {
                device: u64::from_le_bytes(serial_or_device),
                inode: u64::from_le_bytes(inode),
            }
        } else {
            let mut file_id = [0_u8; 16];
            file_id.copy_from_slice(&payload[8..24]);
            NativeFileIdParts::Windows {
                volume_serial: u64::from_le_bytes(serial_or_device),
                file_id,
            }
        }
    }
}

/// Why a filesystem observation cannot provide a stable native file identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedFileIdentityReason {
    /// The target platform has no implementation in this crate.
    UnsupportedPlatform,
    /// The filesystem or remote protocol does not implement the requested identity class.
    FileSystemDoesNotSupportFileIds,
    /// The platform returned its documented empty/unsupported identifier.
    ZeroIdentifier,
}

/// Result of probing a path without conflating unsupported filesystems with real I/O failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeFileIdProbe {
    /// The filesystem supplied a usable identifier.
    Supported(NativeFileIdKey),
    /// The path was accessible but no usable identifier is available.
    Unsupported(UnsupportedFileIdentityReason),
}

/// A real I/O or key-construction failure while probing a path.
#[derive(Debug)]
pub enum NativeFileIdProbeError {
    /// Opening or querying the path failed.
    Io(io::Error),
    /// The platform returned fields that cannot form a canonical IVFI key.
    InvalidIdentity(NativeFileIdKeyError),
}

impl fmt::Display for NativeFileIdProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "native file identity I/O failed: {error}"),
            Self::InvalidIdentity(error) => write!(formatter, "native file identity is invalid: {error}"),
        }
    }
}

impl std::error::Error for NativeFileIdProbeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::InvalidIdentity(error) => Some(error),
        }
    }
}

impl From<io::Error> for NativeFileIdProbeError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<NativeFileIdKeyError> for NativeFileIdProbeError {
    fn from(error: NativeFileIdKeyError) -> Self {
        Self::InvalidIdentity(error)
    }
}

/// Probes one native path for a filesystem-provided identity.
///
/// Unsupported filesystem capabilities are returned as [`NativeFileIdProbe::Unsupported`]. A
/// missing path, denied access, sharing violation, or other genuine I/O failure is returned as an
/// error.
///
/// # Errors
///
/// Returns [`NativeFileIdProbeError`] when metadata cannot be read, the native query fails for a
/// reason other than an explicitly unsupported capability, or returned fields are malformed.
pub fn probe_path(path: &Path) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    probe_path_platform(path)
}

/// Probes the identity of an already-open file handle.
///
/// This is the race-resistant counterpart to [`probe_path`]: consumers that will read the file
/// should validate identity from this same handle rather than observing a path and reopening it.
///
/// # Errors
///
/// Returns an error for a failed native query or malformed native fields. Unsupported filesystem
/// capabilities are represented by [`NativeFileIdProbe::Unsupported`].
pub fn probe_file(file: &std::fs::File) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    probe_file_platform(file)
}

#[cfg(unix)]
fn probe_path_platform(path: &Path) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    probe_file_platform(&std::fs::File::open(path)?)
}

#[cfg(unix)]
fn probe_file_platform(file: &std::fs::File) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    use std::os::unix::fs::MetadataExt;

    let metadata = file.metadata()?;
    let key = NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
        device: metadata.dev(),
        inode: metadata.ino(),
    })?;
    Ok(NativeFileIdProbe::Supported(key))
}

#[cfg(windows)]
fn probe_path_platform(path: &Path) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let file = OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    query_windows_file_id(&file)
}

#[cfg(windows)]
fn probe_file_platform(file: &std::fs::File) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    query_windows_file_id(file)
}

#[cfg(not(any(unix, windows)))]
fn probe_path_platform(_path: &Path) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    Ok(NativeFileIdProbe::Unsupported(
        UnsupportedFileIdentityReason::UnsupportedPlatform,
    ))
}

#[cfg(not(any(unix, windows)))]
fn probe_file_platform(_file: &std::fs::File) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    Ok(NativeFileIdProbe::Unsupported(
        UnsupportedFileIdentityReason::UnsupportedPlatform,
    ))
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "GetFileInformationByHandleEx is the sole raw Windows boundary; the borrowed File owns a live HANDLE, FILE_ID_INFO is correctly sized and initialized, and the call cannot retain either pointer"
)]
fn query_windows_file_id(file: &std::fs::File) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx};

    let mut information = FILE_ID_INFO::default();
    let buffer_size =
        u32::try_from(size_of::<FILE_ID_INFO>()).map_err(|_| NativeFileIdKeyError::InvalidLength)?;
    let succeeded = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            std::ptr::from_mut(&mut information).cast(),
            buffer_size,
        )
    };
    if succeeded == 0 {
        let error = io::Error::last_os_error();
        let unsupported = error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok())
            .is_some_and(|code| {
                matches!(
                    code,
                    ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED
                )
            });
        if unsupported {
            return Ok(NativeFileIdProbe::Unsupported(
                UnsupportedFileIdentityReason::FileSystemDoesNotSupportFileIds,
            ));
        }
        return Err(NativeFileIdProbeError::Io(error));
    }
    windows_fields_to_probe(information.VolumeSerialNumber, information.FileId.Identifier)
}

#[cfg(any(test, windows))]
fn windows_fields_to_probe(
    volume_serial: u64,
    file_id: [u8; 16],
) -> Result<NativeFileIdProbe, NativeFileIdProbeError> {
    if file_id.iter().all(|byte| *byte == 0) {
        return Ok(NativeFileIdProbe::Unsupported(
            UnsupportedFileIdentityReason::ZeroIdentifier,
        ));
    }
    NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
        volume_serial,
        file_id,
    })
    .map(NativeFileIdProbe::Supported)
    .map_err(NativeFileIdProbeError::InvalidIdentity)
}

#[cfg(test)]
mod tests {
    #[cfg(any(unix, windows))]
    use std::fs;
    #[cfg(any(unix, windows))]
    use std::io;

    use super::{
        HEADER_LEN, MAGIC, MAX_NATIVE_FILE_ID_BLOB_LEN, NativeFileIdKey, NativeFileIdKeyError,
        NativeFileIdParts, NativeFileIdProbe, UnsupportedFileIdentityReason, VERSION, WINDOWS_PLATFORM,
        windows_fields_to_probe,
    };

    #[test]
    fn windows_golden_blob_is_stable() -> Result<(), Box<dyn std::error::Error>> {
        let file_id = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
        ];
        let key = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
            volume_serial: 0x0102_0304_0506_0708,
            file_id,
        })?;
        let mut expected = Vec::from(*MAGIC);
        expected.extend_from_slice(&[
            VERSION,
            WINDOWS_PLATFORM,
            0,
            0,
            24,
            0,
            0,
            0,
            0x08,
            0x07,
            0x06,
            0x05,
            0x04,
            0x03,
            0x02,
            0x01,
        ]);
        expected.extend_from_slice(&file_id);
        assert_eq!(key.as_blob(), expected);
        assert_eq!(NativeFileIdKey::try_from_blob(&expected)?, key);
        assert_eq!(
            key.parts(),
            NativeFileIdParts::Windows {
                volume_serial: 0x0102_0304_0506_0708,
                file_id,
            }
        );
        Ok(())
    }

    #[test]
    fn rejects_malformed_blobs() -> Result<(), Box<dyn std::error::Error>> {
        let valid = NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
            device: 42,
            inode: 99,
        })?;
        let mut cases = Vec::new();
        cases.push(Vec::new());
        cases.push(vec![0_u8; MAX_NATIVE_FILE_ID_BLOB_LEN + 1]);

        let mut bad_magic = valid.as_blob().to_vec();
        bad_magic[0] = b'X';
        cases.push(bad_magic);

        let mut bad_version = valid.as_blob().to_vec();
        bad_version[4] = 2;
        cases.push(bad_version);

        let mut bad_platform = valid.as_blob().to_vec();
        bad_platform[5] = 99;
        cases.push(bad_platform);

        let mut bad_flags = valid.as_blob().to_vec();
        bad_flags[6] = 1;
        cases.push(bad_flags);

        let mut bad_declared_length = valid.as_blob().to_vec();
        bad_declared_length[8..12].copy_from_slice(&15_u32.to_le_bytes());
        cases.push(bad_declared_length);

        let mut bad_payload_length = valid.as_blob().to_vec();
        bad_payload_length.push(0);
        bad_payload_length[8..12].copy_from_slice(&17_u32.to_le_bytes());
        cases.push(bad_payload_length);

        for blob in cases {
            assert!(NativeFileIdKey::try_from_blob(&blob).is_err());
        }
        Ok(())
    }

    #[test]
    fn zero_windows_identifier_is_unsupported_not_io() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            windows_fields_to_probe(123, [0_u8; 16])?,
            NativeFileIdProbe::Unsupported(UnsupportedFileIdentityReason::ZeroIdentifier)
        );
        assert_eq!(
            NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
                volume_serial: 123,
                file_id: [0_u8; 16],
            }),
            Err(NativeFileIdKeyError::ZeroWindowsFileId)
        );
        Ok(())
    }

    #[test]
    fn canonical_size_is_bounded() {
        assert_eq!(MAX_NATIVE_FILE_ID_BLOB_LEN, HEADER_LEN + 24);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn missing_path_is_io_not_unsupported() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let missing = directory.path().join("missing.png");
        let error = super::probe_path(&missing)
            .err()
            .ok_or("missing path unexpectedly probed")?;
        match error {
            super::NativeFileIdProbeError::Io(error) => {
                assert_eq!(error.kind(), io::ErrorKind::NotFound);
            }
            super::NativeFileIdProbeError::InvalidIdentity(error) => {
                return Err(format!("missing path produced an identity error: {error}").into());
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_path_and_handle_report_the_same_supported_identity() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("identity.png");
        fs::write(&path, b"identity")?;
        let NativeFileIdProbe::Supported(path_identity) = super::probe_path(&path)? else {
            return Err("the local filesystem did not expose a native file identity".into());
        };
        let NativeFileIdProbe::Supported(handle_identity) = super::probe_file(&fs::File::open(&path)?)?
        else {
            return Err("the opened file handle did not expose a native file identity".into());
        };
        assert_eq!(path_identity, handle_identity);
        #[cfg(unix)]
        assert_eq!(path_identity.platform(), super::NativeFileIdPlatform::Unix);
        #[cfg(windows)]
        assert_eq!(path_identity.platform(), super::NativeFileIdPlatform::Windows);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_rename_preserves_identity() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let before = directory.path().join("before.png");
        let after = directory.path().join("after.png");
        fs::write(&before, b"original")?;
        let first = super::probe_path(&before)?;
        fs::rename(&before, &after)?;
        let renamed = super::probe_path(&after)?;
        assert_eq!(first, renamed);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_replacement_at_same_path_changes_identity() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let selected_path = directory.path().join("selected.png");
        let retired_path = directory.path().join("retired.png");
        let replacement_path = directory.path().join("replacement.png");
        fs::write(&selected_path, b"original")?;
        fs::write(&replacement_path, b"replacement")?;
        let original = super::probe_path(&selected_path)?;
        fs::rename(&selected_path, &retired_path)?;
        fs::rename(&replacement_path, &selected_path)?;
        let replacement = super::probe_path(&selected_path)?;
        assert_ne!(original, replacement);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_hard_links_share_identity() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first_path = directory.path().join("first.png");
        let linked_path = directory.path().join("linked.png");
        fs::write(&first_path, b"shared")?;
        fs::hard_link(&first_path, &linked_path)?;
        assert_eq!(super::probe_path(&first_path)?, super::probe_path(&linked_path)?);
        Ok(())
    }
}
