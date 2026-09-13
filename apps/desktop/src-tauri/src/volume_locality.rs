//! Whether a source file lives on a local volume and may receive a preview-cache write.
//!
//! Network shares are decoded in RAM like local files; they are never persisted into the on-disk
//! preview cache. Windows mapped-drive letters go through `GetDriveTypeW`. A path component named
//! `infinite-viewer-network-volume` is a test fixture for CI without a NAS.

use std::path::Path;

/// Well-known path component that forces network classification in tests.
pub const NETWORK_VOLUME_FIXTURE_COMPONENT: &str = "infinite-viewer-network-volume";

/// Locality of the volume that holds a media source path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeLocality {
    /// A local disk (or an unclassified path that must not disable caching).
    Local,
    /// A remote/network volume. Preview blobs must not be written for these paths.
    Network,
}

/// Returns `true` when a decoded preview may be written to the on-disk cache.
#[must_use]
pub const fn should_persist_preview_cache(locality: VolumeLocality) -> bool {
    matches!(locality, VolumeLocality::Local)
}

/// Classifies a source path. Unknown/unprobeable paths fail open to [`VolumeLocality::Local`].
#[must_use]
pub fn classify_volume_path(path: &Path) -> VolumeLocality {
    if path
        .components()
        .any(|component| component.as_os_str() == NETWORK_VOLUME_FIXTURE_COMPONENT)
    {
        return VolumeLocality::Network;
    }
    if path_looks_like_windows_unc(path) {
        return VolumeLocality::Network;
    }
    classify_volume_path_native(path)
}

fn path_looks_like_windows_unc(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let extended_unc = raw.starts_with("\\\\?\\UNC\\") || raw.starts_with("//?/UNC/");
    let classic_unc = (raw.starts_with("\\\\") && !raw.starts_with("\\\\?\\") && !raw.starts_with("\\\\.\\"))
        || (cfg!(windows) && raw.starts_with("//") && !raw.starts_with("//./") && !raw.starts_with("//?/"));
    extended_unc || classic_unc
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "statfs + MNT_LOCAL is the documented macOS probe for a non-local volume"
)]
fn classify_volume_path_native(path: &Path) -> VolumeLocality {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return VolumeLocality::Local;
    };
    let mut buffer = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c_path` is a NUL-terminated native path; `buffer` is a valid `statfs` out-pointer
    // that this function alone writes. The call does not retain either pointer.
    let result = unsafe { libc::statfs(c_path.as_ptr(), buffer.as_mut_ptr()) };
    if result != 0 {
        return VolumeLocality::Local;
    }
    // SAFETY: `statfs` returned 0, so the out-pointer holds an initialized `statfs`.
    let flags = unsafe { buffer.assume_init() }.f_flags;
    if flags & libc::MNT_LOCAL.cast_unsigned() == 0 {
        VolumeLocality::Network
    } else {
        VolumeLocality::Local
    }
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "GetDriveTypeW is the Win32 volume locality probe; mapped letters are DRIVE_REMOTE"
)]
fn classify_volume_path_native(path: &Path) -> VolumeLocality {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{DRIVE_REMOTE, GetDriveTypeW};

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    // SAFETY: `wide` is a NUL-terminated UTF-16 path borrowed only for the duration of the call.
    let drive_type = unsafe { GetDriveTypeW(wide.as_ptr()) };
    if drive_type == DRIVE_REMOTE {
        VolumeLocality::Network
    } else {
        VolumeLocality::Local
    }
}

#[cfg(target_os = "linux")]
#[allow(
    unsafe_code,
    reason = "statfs f_type distinguishes NFS/CIFS/SMB from local disks on Linux"
)]
fn classify_volume_path_native(path: &Path) -> VolumeLocality {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    const NFS_SUPER_MAGIC: u64 = 0x6969;
    const SMB_SUPER_MAGIC: u64 = 0x517B;
    const CIFS_MAGIC_NUMBER: u64 = 0xFF53_4D42;
    const SMB2_MAGIC_NUMBER: u64 = 0xFE53_4D42;
    const AFS_FS_MAGIC: u64 = 0x5346_414F;
    const NINEP_MAGIC: u64 = 0x0102_1997;

    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return VolumeLocality::Local;
    };
    let mut buffer = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c_path` is a NUL-terminated native path; `buffer` is a valid `statfs` out-pointer.
    let result = unsafe { libc::statfs(c_path.as_ptr(), buffer.as_mut_ptr()) };
    if result != 0 {
        return VolumeLocality::Local;
    }
    // SAFETY: `statfs` returned 0, so the out-pointer holds an initialized `statfs`.
    let fs_type = unsafe { buffer.assume_init() }.f_type as u64;
    if matches!(
        fs_type,
        NFS_SUPER_MAGIC
            | SMB_SUPER_MAGIC
            | CIFS_MAGIC_NUMBER
            | SMB2_MAGIC_NUMBER
            | AFS_FS_MAGIC
            | NINEP_MAGIC
    ) {
        VolumeLocality::Network
    } else {
        VolumeLocality::Local
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn classify_volume_path_native(_path: &Path) -> VolumeLocality {
    VolumeLocality::Local
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        NETWORK_VOLUME_FIXTURE_COMPONENT, VolumeLocality, classify_volume_path, should_persist_preview_cache,
    };

    #[test]
    fn fixture_network_component_never_writes_preview_cache() {
        let path = Path::new("/tmp")
            .join(NETWORK_VOLUME_FIXTURE_COMPONENT)
            .join("photo.jpg");
        assert_eq!(classify_volume_path(&path), VolumeLocality::Network);
        assert!(!should_persist_preview_cache(VolumeLocality::Network));
        assert!(should_persist_preview_cache(VolumeLocality::Local));
    }

    #[test]
    fn windows_unc_strings_are_network_even_on_unix_hosts() {
        assert_eq!(
            classify_volume_path(Path::new(r"\\nas\photos\raw\img.dng")),
            VolumeLocality::Network,
        );
        assert_eq!(
            classify_volume_path(Path::new(r"\\?\UNC\nas\photos\img.jpg")),
            VolumeLocality::Network,
        );
    }

    #[test]
    fn local_temporary_directory_is_not_treated_as_a_network_share() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        assert_eq!(classify_volume_path(directory.path()), VolumeLocality::Local);
        Ok(())
    }
}
