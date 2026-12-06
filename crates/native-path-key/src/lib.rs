//! A reversible, versioned BLOB key for native filesystem paths.
//!
//! The canonical binary layout is `IVPK`, version `1`, platform, kind, zero flags, little-endian
//! payload length, then native path payload:
//!
//! ```text
//! 0..4   magic "IVPK"
//! 4      version (1)
//! 5      platform (1 Unix bytes, 2 Windows UTF-16LE)
//! 6      kind (1 absolute, 2 relative)
//! 7      flags (must be 0)
//! 8..12  payload byte length (u32 little-endian)
//! 12..   payload
//! ```
//!
//! The key is suitable for `SQLite` `BLOB` storage only. User-facing display is intentionally a
//! separate lossy operation and cannot become an identity key.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

const MAGIC: [u8; 4] = *b"IVPK";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 12;
const FLAGS_NONE: u8 = 0;
/// Upper bound for a persisted native path payload.
pub const MAX_PAYLOAD_LEN: usize = 128 * 1024;

/// A canonical native-path key kept in memory as its exact persistence BLOB.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativePathKey {
    blob: Box<[u8]>,
}

/// The native platform representation encoded in a [`NativePathKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NativePathPlatform {
    Unix = 1,
    Windows = 2,
}

/// Whether a path is absolute or relative to a separately identified root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NativePathKind {
    Absolute = 1,
    Relative = 2,
}

/// A strict BLOB codec or native-path validation failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum NativePathKeyError {
    #[error("native path is empty")]
    EmptyPath,
    #[error("native path contains an interior NUL byte or UTF-16 unit")]
    InteriorNul,
    #[error("relative native paths cannot contain current-directory or parent-directory traversal")]
    RelativeTraversal,
    #[error("absolute native paths cannot contain parent-directory traversal")]
    AbsoluteTraversal,
    #[error("the path kind is {actual:?}, expected {expected:?}")]
    KindMismatch {
        expected: NativePathKind,
        actual: NativePathKind,
    },
    #[error("native path key header is malformed")]
    MalformedHeader,
    #[error("native path key version {0} is unsupported")]
    UnsupportedVersion(u8),
    #[error("native path key platform tag {0} is unsupported")]
    UnsupportedPlatform(u8),
    #[error("native path key kind tag {0} is unsupported")]
    UnsupportedKind(u8),
    #[error("native path key flags must be zero, received {0}")]
    UnsupportedFlags(u8),
    #[error("native path key payload length is malformed: declared {declared}, available {available}")]
    LengthMismatch { declared: usize, available: usize },
    #[error("native path key payload is too large: {actual} bytes, maximum {maximum}")]
    PayloadTooLarge { actual: usize, maximum: usize },
    #[error("native path key has trailing bytes after its payload")]
    TrailingBytes,
    #[error("Windows UTF-16LE native path payload has an odd byte length")]
    MalformedWindowsUtf16,
    #[error("native path key belongs to {encoded:?}, but this process is {current:?}")]
    PlatformMismatch {
        encoded: NativePathPlatform,
        current: NativePathPlatform,
    },
}

impl NativePathKey {
    /// Creates a reversible key from a current-platform absolute path.
    ///
    /// # Errors
    ///
    /// Returns an error for empty paths, NULs, parent traversal, or a non-absolute path.
    pub fn from_absolute_path(path: &Path) -> Result<Self, NativePathKeyError> {
        Self::from_path(path, NativePathKind::Absolute)
    }

    /// Creates a reversible key from a current-platform relative path.
    ///
    /// # Errors
    ///
    /// Returns an error for empty paths, NULs, `.`/`..` traversal, or an absolute path.
    pub fn from_relative_path(path: &Path) -> Result<Self, NativePathKeyError> {
        Self::from_path(path, NativePathKind::Relative)
    }

    /// Strictly reads an exact `IVPK` BLOB from `SQLite` or another binary store.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed headers, unsupported metadata, length discrepancies,
    /// trailing bytes, invalid native payloads, or a kind/payload mismatch.
    pub fn from_blob(blob: impl Into<Box<[u8]>>) -> Result<Self, NativePathKeyError> {
        let blob = blob.into();
        let metadata = parse_blob(&blob)?;
        validate_payload(metadata.platform, metadata.kind, metadata.payload)?;
        Ok(Self { blob })
    }

    /// Returns the canonical BLOB for `SQLite` persistence.
    #[must_use]
    pub fn as_blob(&self) -> &[u8] {
        &self.blob
    }

    /// Returns the platform encoded in this key.
    #[must_use]
    pub fn platform(&self) -> NativePathPlatform {
        // A `NativePathKey` can only be constructed through validated constructors.
        parse_blob(&self.blob).map_or(NativePathPlatform::Unix, |metadata| metadata.platform)
    }

    /// Returns whether this key is absolute or relative.
    #[must_use]
    pub fn kind(&self) -> NativePathKind {
        // A `NativePathKey` can only be constructed through validated constructors.
        parse_blob(&self.blob).map_or(NativePathKind::Relative, |metadata| metadata.kind)
    }

    /// Returns a display-only string. It is never a persistence or identity value.
    #[must_use]
    pub fn display_lossy(&self) -> String {
        let metadata = parse_blob(&self.blob);
        match metadata {
            Ok(ParsedBlob {
                platform: NativePathPlatform::Unix,
                payload,
                ..
            }) => String::from_utf8_lossy(payload).into_owned(),
            Ok(ParsedBlob {
                platform: NativePathPlatform::Windows,
                payload,
                ..
            }) => String::from_utf16_lossy(&decode_utf16le(payload).unwrap_or_default()),
            Err(_) => String::new(),
        }
    }

    /// Decodes this key to an OS-native path only when its platform tag matches the process.
    ///
    /// # Errors
    ///
    /// Returns [`NativePathKeyError::PlatformMismatch`] rather than converting a key for another
    /// operating system.
    #[cfg(unix)]
    pub fn to_path_buf(&self) -> Result<PathBuf, NativePathKeyError> {
        use std::os::unix::ffi::OsStringExt;

        let metadata = parse_blob(&self.blob)?;
        match metadata.platform {
            NativePathPlatform::Unix => Ok(PathBuf::from(OsString::from_vec(metadata.payload.to_vec()))),
            NativePathPlatform::Windows => Err(NativePathKeyError::PlatformMismatch {
                encoded: NativePathPlatform::Windows,
                current: NativePathPlatform::Unix,
            }),
        }
    }

    /// Decodes this key to an OS-native path only when its platform tag matches the process.
    ///
    /// # Errors
    ///
    /// Returns [`NativePathKeyError::PlatformMismatch`] rather than converting a key for another
    /// operating system.
    #[cfg(windows)]
    pub fn to_path_buf(&self) -> Result<PathBuf, NativePathKeyError> {
        use std::os::windows::ffi::OsStringExt;

        let metadata = parse_blob(&self.blob)?;
        match metadata.platform {
            NativePathPlatform::Unix => Err(NativePathKeyError::PlatformMismatch {
                encoded: NativePathPlatform::Unix,
                current: NativePathPlatform::Windows,
            }),
            NativePathPlatform::Windows => Ok(PathBuf::from(OsString::from_wide(&decode_utf16le(
                metadata.payload,
            )?))),
        }
    }

    #[cfg(unix)]
    fn from_path(path: &Path, expected_kind: NativePathKind) -> Result<Self, NativePathKeyError> {
        use std::os::unix::ffi::OsStrExt;

        validate_current_platform_path(path, expected_kind)?;
        let normalized;
        let path = if expected_kind == NativePathKind::Relative {
            normalized = normalize_relative_path(path)?;
            normalized.as_path()
        } else {
            path
        };
        let payload = path.as_os_str().as_bytes();
        Self::from_parts(NativePathPlatform::Unix, expected_kind, payload)
    }

    #[cfg(windows)]
    fn from_path(path: &Path, expected_kind: NativePathKind) -> Result<Self, NativePathKeyError> {
        use std::os::windows::ffi::OsStrExt;

        validate_current_platform_path(path, expected_kind)?;
        let normalized;
        let path = if expected_kind == NativePathKind::Relative {
            normalized = normalize_relative_path(path)?;
            normalized.as_path()
        } else {
            path
        };
        let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
        Self::from_parts(
            NativePathPlatform::Windows,
            expected_kind,
            &encode_utf16le(&units),
        )
    }

    fn from_parts(
        platform: NativePathPlatform,
        kind: NativePathKind,
        payload: &[u8],
    ) -> Result<Self, NativePathKeyError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(NativePathKeyError::PayloadTooLarge {
                actual: payload.len(),
                maximum: MAX_PAYLOAD_LEN,
            });
        }
        validate_payload(platform, kind, payload)?;
        let length = u32::try_from(payload.len()).map_err(|_| NativePathKeyError::LengthMismatch {
            declared: payload.len(),
            available: usize::try_from(u32::MAX).unwrap_or(usize::MAX),
        })?;
        let mut blob = Vec::with_capacity(HEADER_LEN.saturating_add(payload.len()));
        blob.extend_from_slice(&MAGIC);
        blob.push(VERSION);
        blob.push(platform as u8);
        blob.push(kind as u8);
        blob.push(FLAGS_NONE);
        blob.extend_from_slice(&length.to_le_bytes());
        blob.extend_from_slice(payload);
        Ok(Self {
            blob: blob.into_boxed_slice(),
        })
    }

    /// Returns the parent directory key, or `None` at the filesystem root or a single-component
    /// relative path.
    ///
    /// Parent identity is derived from the native payload, never from a display string.
    ///
    /// # Errors
    ///
    /// Returns an error when the stored BLOB cannot be parsed.
    pub fn parent(&self) -> Result<Option<Self>, NativePathKeyError> {
        let metadata = parse_blob(&self.blob)?;
        match metadata.platform {
            NativePathPlatform::Unix => unix_parent(metadata.kind, metadata.payload),
            NativePathPlatform::Windows => windows_parent(metadata.kind, metadata.payload),
        }
    }

    /// Returns the last path component as native payload bytes.
    ///
    /// Unix values are the raw file-name bytes. Windows values are the UTF-16LE units of the
    /// last component. This is never a display string.
    ///
    /// # Errors
    ///
    /// Returns an error when the stored BLOB cannot be parsed or has no file-name component.
    pub fn file_name_payload(&self) -> Result<&[u8], NativePathKeyError> {
        let metadata = parse_blob(&self.blob)?;
        match metadata.platform {
            NativePathPlatform::Unix => unix_file_name(metadata.payload),
            NativePathPlatform::Windows => windows_file_name(metadata.payload),
        }
    }

    /// Counts relative path components using native separators, not display text.
    ///
    /// # Errors
    ///
    /// Returns [`NativePathKeyError::KindMismatch`] for an absolute key, or a parse error for a
    /// malformed BLOB.
    pub fn relative_component_count(&self) -> Result<usize, NativePathKeyError> {
        let metadata = parse_blob(&self.blob)?;
        if metadata.kind != NativePathKind::Relative {
            return Err(NativePathKeyError::KindMismatch {
                expected: NativePathKind::Relative,
                actual: metadata.kind,
            });
        }
        Ok(match metadata.platform {
            NativePathPlatform::Unix => unix_relative_component_count(metadata.payload),
            NativePathPlatform::Windows => windows_relative_component_count(metadata.payload)?,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct ParsedBlob<'a> {
    platform: NativePathPlatform,
    kind: NativePathKind,
    payload: &'a [u8],
}

fn parse_blob(blob: &[u8]) -> Result<ParsedBlob<'_>, NativePathKeyError> {
    if blob.len() < HEADER_LEN || blob[..4] != MAGIC {
        return Err(NativePathKeyError::MalformedHeader);
    }
    if blob[4] != VERSION {
        return Err(NativePathKeyError::UnsupportedVersion(blob[4]));
    }
    let platform = match blob[5] {
        1 => NativePathPlatform::Unix,
        2 => NativePathPlatform::Windows,
        value => return Err(NativePathKeyError::UnsupportedPlatform(value)),
    };
    let kind = match blob[6] {
        1 => NativePathKind::Absolute,
        2 => NativePathKind::Relative,
        value => return Err(NativePathKeyError::UnsupportedKind(value)),
    };
    if blob[7] != FLAGS_NONE {
        return Err(NativePathKeyError::UnsupportedFlags(blob[7]));
    }
    let declared =
        usize::try_from(u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]])).unwrap_or(usize::MAX);
    if declared > MAX_PAYLOAD_LEN {
        return Err(NativePathKeyError::PayloadTooLarge {
            actual: declared,
            maximum: MAX_PAYLOAD_LEN,
        });
    }
    let available = blob.len().saturating_sub(HEADER_LEN);
    if available < declared {
        return Err(NativePathKeyError::LengthMismatch { declared, available });
    }
    if available > declared {
        return Err(NativePathKeyError::TrailingBytes);
    }
    Ok(ParsedBlob {
        platform,
        kind,
        payload: &blob[HEADER_LEN..],
    })
}

fn normalize_relative_path(path: &Path) -> Result<PathBuf, NativePathKeyError> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => normalized.push(value),
            Component::CurDir | Component::ParentDir => {
                return Err(NativePathKeyError::RelativeTraversal);
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err(NativePathKeyError::KindMismatch {
                    expected: NativePathKind::Relative,
                    actual: NativePathKind::Absolute,
                });
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(NativePathKeyError::EmptyPath);
    }
    Ok(normalized)
}

fn validate_current_platform_path(
    path: &Path,
    expected_kind: NativePathKind,
) -> Result<(), NativePathKeyError> {
    if path.as_os_str().is_empty() {
        return Err(NativePathKeyError::EmptyPath);
    }
    let actual_kind = if path.is_absolute() {
        NativePathKind::Absolute
    } else {
        NativePathKind::Relative
    };
    if actual_kind != expected_kind {
        return Err(NativePathKeyError::KindMismatch {
            expected: expected_kind,
            actual: actual_kind,
        });
    }
    for component in path.components() {
        match (expected_kind, component) {
            (NativePathKind::Relative, Component::CurDir | Component::ParentDir) => {
                return Err(NativePathKeyError::RelativeTraversal);
            }
            (NativePathKind::Absolute, Component::ParentDir) => {
                return Err(NativePathKeyError::AbsoluteTraversal);
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_payload(
    platform: NativePathPlatform,
    kind: NativePathKind,
    payload: &[u8],
) -> Result<(), NativePathKeyError> {
    match platform {
        NativePathPlatform::Unix => validate_unix_payload(kind, payload),
        NativePathPlatform::Windows => validate_windows_payload(kind, payload),
    }
}

fn unix_parent(kind: NativePathKind, payload: &[u8]) -> Result<Option<NativePathKey>, NativePathKeyError> {
    match kind {
        NativePathKind::Absolute => {
            if payload == b"/" {
                return Ok(None);
            }
            let Some(slash) = payload.iter().rposition(|byte| *byte == b'/') else {
                return Err(NativePathKeyError::MalformedHeader);
            };
            let parent = if slash == 0 { b"/" } else { &payload[..slash] };
            NativePathKey::from_parts(NativePathPlatform::Unix, NativePathKind::Absolute, parent).map(Some)
        }
        NativePathKind::Relative => {
            let Some(slash) = payload.iter().rposition(|byte| *byte == b'/') else {
                return Ok(None);
            };
            NativePathKey::from_parts(
                NativePathPlatform::Unix,
                NativePathKind::Relative,
                &payload[..slash],
            )
            .map(Some)
        }
    }
}

fn unix_file_name(payload: &[u8]) -> Result<&[u8], NativePathKeyError> {
    if payload == b"/" {
        return Err(NativePathKeyError::EmptyPath);
    }
    payload
        .rsplit(|byte| *byte == b'/')
        .next()
        .filter(|component| !component.is_empty())
        .ok_or(NativePathKeyError::EmptyPath)
}

fn unix_relative_component_count(payload: &[u8]) -> usize {
    payload
        .split(|byte| *byte == b'/')
        .filter(|component| !component.is_empty())
        .count()
}

fn windows_parent(kind: NativePathKind, payload: &[u8]) -> Result<Option<NativePathKey>, NativePathKeyError> {
    let units = decode_utf16le(payload)?;
    let Some((name_start, _name_len)) = windows_last_component_range(&units) else {
        return Ok(None);
    };
    if name_start == 0 {
        return Ok(None);
    }
    let mut parent_end = name_start;
    while parent_end > 0 && is_windows_separator(units[parent_end - 1]) {
        parent_end -= 1;
    }
    if parent_end == 0 {
        return Ok(None);
    }
    let mut parent = units[..parent_end].to_vec();
    if kind == NativePathKind::Absolute && windows_needs_root_separator(&parent) {
        parent.push(u16::from(b'\\'));
    }
    NativePathKey::from_parts(NativePathPlatform::Windows, kind, &encode_utf16le(&parent)).map(Some)
}

fn windows_needs_root_separator(units: &[u16]) -> bool {
    units.len() == 2 && is_ascii_alpha(units[0]) && units[1] == u16::from(b':')
}

fn windows_file_name(payload: &[u8]) -> Result<&[u8], NativePathKeyError> {
    let units = decode_utf16le(payload)?;
    let Some((start, len)) = windows_last_component_range(&units) else {
        return Err(NativePathKeyError::EmptyPath);
    };
    let byte_start = start.saturating_mul(2);
    let byte_end = start.saturating_add(len).saturating_mul(2);
    payload
        .get(byte_start..byte_end)
        .ok_or(NativePathKeyError::MalformedWindowsUtf16)
}

fn windows_relative_component_count(payload: &[u8]) -> Result<usize, NativePathKeyError> {
    let units = decode_utf16le(payload)?;
    Ok(windows_components(&units).count())
}

fn windows_last_component_range(units: &[u16]) -> Option<(usize, usize)> {
    let mut end = units.len();
    while end > 0 && is_windows_separator(units[end - 1]) {
        end -= 1;
    }
    if end == 0 {
        return None;
    }
    let mut start = end;
    while start > 0 && !is_windows_separator(units[start - 1]) {
        start -= 1;
    }
    Some((start, end.saturating_sub(start)))
}

fn is_windows_separator(unit: u16) -> bool {
    unit == u16::from(b'\\') || unit == u16::from(b'/')
}

fn validate_unix_payload(kind: NativePathKind, payload: &[u8]) -> Result<(), NativePathKeyError> {
    if payload.is_empty() {
        return Err(NativePathKeyError::EmptyPath);
    }
    if payload.contains(&0) {
        return Err(NativePathKeyError::InteriorNul);
    }
    let actual_kind = if payload.starts_with(b"/") {
        NativePathKind::Absolute
    } else {
        NativePathKind::Relative
    };
    if actual_kind != kind {
        return Err(NativePathKeyError::KindMismatch {
            expected: kind,
            actual: actual_kind,
        });
    }
    if payload == b"/" {
        return Ok(());
    }
    for (index, component) in payload.split(|byte| *byte == b'/').enumerate() {
        if component.is_empty() {
            if index == 0 && kind == NativePathKind::Absolute {
                continue;
            }
            return traversal_error(kind);
        }
        if component == b"." || component == b".." {
            return traversal_error(kind);
        }
    }
    Ok(())
}

fn validate_windows_payload(kind: NativePathKind, payload: &[u8]) -> Result<(), NativePathKeyError> {
    let units = decode_utf16le(payload)?;
    if units.is_empty() {
        return Err(NativePathKeyError::EmptyPath);
    }
    if units.contains(&0) {
        return Err(NativePathKeyError::InteriorNul);
    }
    let actual_kind = windows_path_kind(&units);
    if actual_kind != kind {
        return Err(NativePathKeyError::KindMismatch {
            expected: kind,
            actual: actual_kind,
        });
    }
    for component in windows_components(&units) {
        if component == [u16::from(b'.')] || component == [u16::from(b'.'), u16::from(b'.')] {
            return traversal_error(kind);
        }
    }
    Ok(())
}

const fn traversal_error(kind: NativePathKind) -> Result<(), NativePathKeyError> {
    Err(match kind {
        NativePathKind::Absolute => NativePathKeyError::AbsoluteTraversal,
        NativePathKind::Relative => NativePathKeyError::RelativeTraversal,
    })
}

fn windows_path_kind(units: &[u16]) -> NativePathKind {
    let is_separator = |unit: u16| unit == u16::from(b'\\') || unit == u16::from(b'/');
    let is_drive_absolute =
        units.len() >= 3 && is_ascii_alpha(units[0]) && units[1] == u16::from(b':') && is_separator(units[2]);
    let is_unc = units.len() >= 2 && is_separator(units[0]) && is_separator(units[1]);
    if is_drive_absolute || is_unc {
        NativePathKind::Absolute
    } else {
        NativePathKind::Relative
    }
}

fn windows_components(units: &[u16]) -> impl Iterator<Item = &[u16]> {
    units
        .split(|unit| *unit == u16::from(b'\\') || *unit == u16::from(b'/'))
        .filter(|component| !component.is_empty())
}

const fn is_ascii_alpha(unit: u16) -> bool {
    matches!(unit, 65..=90 | 97..=122)
}

fn encode_utf16le(units: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.len().saturating_mul(2));
    for unit in units {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn decode_utf16le(bytes: &[u8]) -> Result<Vec<u16>, NativePathKeyError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(NativePathKeyError::MalformedWindowsUtf16);
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        HEADER_LEN, MAGIC, MAX_PAYLOAD_LEN, NativePathKey, NativePathKeyError, NativePathKind,
        NativePathPlatform, VERSION, encode_utf16le,
    };

    fn blob(platform: u8, kind: u8, flags: u8, payload: &[u8]) -> Vec<u8> {
        let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        let mut value = Vec::from(MAGIC);
        value.extend([VERSION, platform, kind, flags]);
        value.extend(length.to_le_bytes());
        value.extend(payload);
        value
    }

    #[cfg(unix)]
    #[test]
    fn unix_non_utf8_absolute_path_round_trips_without_loss() -> Result<(), NativePathKeyError> {
        use std::os::unix::ffi::OsStringExt;

        let path = PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', b'a', 0xff, b'b']));
        let key = NativePathKey::from_absolute_path(&path)?;
        assert_eq!(key.platform(), NativePathPlatform::Unix);
        assert_eq!(key.kind(), NativePathKind::Absolute);
        assert_eq!(key.to_path_buf()?, path);
        assert_eq!(NativePathKey::from_blob(key.as_blob().to_vec())?, key);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn distinct_invalid_utf8_paths_do_not_collide() -> Result<(), NativePathKeyError> {
        use std::os::unix::ffi::OsStringExt;

        let left = NativePathKey::from_absolute_path(&PathBuf::from(std::ffi::OsString::from_vec(vec![
            b'/', 0xff,
        ])))?;
        let right = NativePathKey::from_absolute_path(&PathBuf::from(std::ffi::OsString::from_vec(vec![
            b'/', 0xfe,
        ])))?;
        assert_ne!(left, right);
        assert_eq!(left.display_lossy(), right.display_lossy());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn parent_and_file_name_use_native_payload_not_display() -> Result<(), NativePathKeyError> {
        use std::os::unix::ffi::OsStringExt;

        let path = PathBuf::from(std::ffi::OsString::from_vec(vec![
            b'/', b'a', 0xff, b'b', b'/', b'c',
        ]));
        let key = NativePathKey::from_absolute_path(&path)?;
        let parent = key.parent()?.ok_or(NativePathKeyError::EmptyPath)?;
        assert_eq!(
            parent.to_path_buf()?,
            PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', b'a', 0xff, b'b']))
        );
        assert_eq!(key.file_name_payload()?, b"c");
        assert_eq!(NativePathKey::from_absolute_path(Path::new("/"))?.parent()?, None);
        Ok(())
    }

    #[test]
    fn relative_component_count_distinguishes_direct_children() -> Result<(), NativePathKeyError> {
        assert_eq!(
            NativePathKey::from_relative_path(Path::new("photo.jpg"))?.relative_component_count()?,
            1
        );
        assert_eq!(
            NativePathKey::from_relative_path(Path::new("nested/photo.jpg"))?.relative_component_count()?,
            2
        );
        assert!(matches!(
            NativePathKey::from_blob(blob(1, 1, 0, b"/photos/photo.jpg"))?.relative_component_count(),
            Err(NativePathKeyError::KindMismatch { .. })
        ));
        Ok(())
    }

    #[test]
    fn windows_parent_is_derived_from_utf16_payload() -> Result<(), NativePathKeyError> {
        let payload = encode_utf16le(&[
            u16::from(b'C'),
            u16::from(b':'),
            u16::from(b'\\'),
            u16::from(b'p'),
            u16::from(b'h'),
            u16::from(b'o'),
            u16::from(b't'),
            u16::from(b'o'),
            u16::from(b's'),
            u16::from(b'\\'),
            u16::from(b'a'),
            u16::from(b'.'),
            u16::from(b'j'),
            u16::from(b'p'),
            u16::from(b'g'),
        ]);
        let key = NativePathKey::from_blob(blob(2, 1, 0, &payload))?;
        let parent = key.parent()?.ok_or(NativePathKeyError::EmptyPath)?;
        assert_eq!(
            parent.file_name_payload()?,
            &encode_utf16le(&[
                u16::from(b'p'),
                u16::from(b'h'),
                u16::from(b'o'),
                u16::from(b't'),
                u16::from(b'o'),
                u16::from(b's'),
            ])
        );
        assert_eq!(
            key.file_name_payload()?,
            &encode_utf16le(&[
                u16::from(b'a'),
                u16::from(b'.'),
                u16::from(b'j'),
                u16::from(b'p'),
                u16::from(b'g'),
            ])
        );
        Ok(())
    }

    #[test]
    fn absolute_and_relative_apis_enforce_kind_and_traversal() {
        #[cfg(windows)]
        let absolute_traversal = Path::new(r"C:\photos\..\private");
        #[cfg(not(windows))]
        let absolute_traversal = Path::new("/photos/../private");
        assert!(NativePathKey::from_relative_path(Path::new("nested/photo.png")).is_ok());
        assert_eq!(
            NativePathKey::from_relative_path(Path::new("/photos")),
            Err(NativePathKeyError::KindMismatch {
                expected: NativePathKind::Relative,
                actual: NativePathKind::Absolute,
            })
        );
        assert_eq!(
            NativePathKey::from_relative_path(Path::new("nested/../photo.png")),
            Err(NativePathKeyError::RelativeTraversal)
        );
        assert_eq!(
            NativePathKey::from_absolute_path(absolute_traversal),
            Err(NativePathKeyError::AbsoluteTraversal)
        );
        assert_eq!(
            NativePathKey::from_relative_path(Path::new("")),
            Err(NativePathKeyError::EmptyPath)
        );
    }

    #[test]
    fn rejects_malformed_header_length_flags_and_trailing_bytes() {
        let valid = blob(1, 2, 0, b"photo.png");
        let mut bad_magic = valid.clone();
        bad_magic[0] = b'X';
        assert_eq!(
            NativePathKey::from_blob(bad_magic),
            Err(NativePathKeyError::MalformedHeader)
        );

        let mut bad_version = valid.clone();
        bad_version[4] = 2;
        assert_eq!(
            NativePathKey::from_blob(bad_version),
            Err(NativePathKeyError::UnsupportedVersion(2))
        );

        let mut bad_platform = valid.clone();
        bad_platform[5] = 9;
        assert_eq!(
            NativePathKey::from_blob(bad_platform),
            Err(NativePathKeyError::UnsupportedPlatform(9))
        );

        let mut bad_flags = valid.clone();
        bad_flags[7] = 1;
        assert_eq!(
            NativePathKey::from_blob(bad_flags),
            Err(NativePathKeyError::UnsupportedFlags(1))
        );

        let mut short_payload = valid.clone();
        short_payload[8..12].copy_from_slice(&99_u32.to_le_bytes());
        assert!(matches!(
            NativePathKey::from_blob(short_payload),
            Err(NativePathKeyError::LengthMismatch { .. })
        ));

        let mut trailing = valid;
        trailing.push(b'x');
        assert_eq!(
            NativePathKey::from_blob(trailing),
            Err(NativePathKeyError::TrailingBytes)
        );

        let too_large = blob(1, 2, 0, &vec![b'a'; MAX_PAYLOAD_LEN + 1]);
        assert_eq!(
            NativePathKey::from_blob(too_large),
            Err(NativePathKeyError::PayloadTooLarge {
                actual: MAX_PAYLOAD_LEN + 1,
                maximum: MAX_PAYLOAD_LEN,
            })
        );
    }

    #[test]
    fn windows_utf16_fixture_is_exact_and_checks_kind() -> Result<(), NativePathKeyError> {
        let units = [
            u16::from(b'C'),
            u16::from(b':'),
            u16::from(b'\\'),
            0xd800,
            u16::from(b'x'),
        ];
        let payload = encode_utf16le(&units);
        let key = NativePathKey::from_blob(blob(2, 1, 0, &payload))?;
        assert_eq!(key.platform(), NativePathPlatform::Windows);
        assert_eq!(key.kind(), NativePathKind::Absolute);
        assert_eq!(key.display_lossy(), "C:\\�x");
        assert_eq!(key.as_blob(), blob(2, 1, 0, &payload));
        assert!(matches!(
            NativePathKey::from_blob(blob(2, 2, 0, &payload)),
            Err(NativePathKeyError::KindMismatch { .. })
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn cross_platform_paths_are_never_silently_converted() -> Result<(), NativePathKeyError> {
        let payload = encode_utf16le(&[
            u16::from(b'C'),
            u16::from(b':'),
            u16::from(b'\\'),
            u16::from(b'x'),
        ]);
        let key = NativePathKey::from_blob(blob(2, 1, 0, &payload))?;
        assert_eq!(
            key.to_path_buf(),
            Err(NativePathKeyError::PlatformMismatch {
                encoded: NativePathPlatform::Windows,
                current: NativePathPlatform::Unix,
            })
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_utf16_path_round_trips() -> Result<(), NativePathKeyError> {
        use std::os::windows::ffi::OsStringExt;

        let path = PathBuf::from(std::ffi::OsString::from_wide(&[
            u16::from(b'C'),
            u16::from(b':'),
            u16::from(b'\\'),
            0xd800,
            u16::from(b'x'),
        ]));
        let key = NativePathKey::from_absolute_path(&path)?;
        assert_eq!(key.to_path_buf()?, path);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn extended_length_and_unc_paths_round_trip_without_reencoding() -> Result<(), NativePathKeyError> {
        let long_leaf = format!("{}-東京.png", "é".repeat(180));
        let paths = [
            PathBuf::from(format!(r"\\?\C:\photos\{long_leaf}")),
            PathBuf::from(r"\\server\share\photos\café-東京.png"),
        ];
        for path in paths {
            let key = NativePathKey::from_absolute_path(&path)?;
            assert_eq!(key.kind(), NativePathKind::Absolute);
            assert_eq!(key.to_path_buf()?, path);
            assert_eq!(NativePathKey::from_blob(key.as_blob().to_vec())?, key);
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn legacy_forward_slashes_match_native_windows_components() -> Result<(), NativePathKeyError> {
        let legacy = NativePathKey::from_relative_path(Path::new("nested/photos/image.png"))?;
        let native = NativePathKey::from_relative_path(Path::new("nested\\photos\\image.png"))?;
        assert_eq!(legacy, native);
        Ok(())
    }

    #[test]
    fn rejects_windows_odd_payload_and_unix_kind_mismatch() {
        assert_eq!(
            NativePathKey::from_blob(blob(2, 1, 0, b"a")),
            Err(NativePathKeyError::MalformedWindowsUtf16)
        );
        assert!(matches!(
            NativePathKey::from_blob(blob(1, 1, 0, b"relative")),
            Err(NativePathKeyError::KindMismatch { .. })
        ));
        assert_eq!(
            NativePathKey::from_blob(blob(1, 2, 0, b"a\0b")),
            Err(NativePathKeyError::InteriorNul)
        );
        assert_eq!(
            NativePathKey::from_blob(blob(1, 1, 0, b"/safe/../escape")),
            Err(NativePathKeyError::AbsoluteTraversal)
        );
        assert_eq!(HEADER_LEN, 12);
    }
}
