use objc2::rc::Retained;
use objc2_foundation::{NSFileManager, NSURL};
use std::ffi::{CStr, CString, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

#[allow(
    unsafe_code,
    reason = "Foundation consumes a live NUL-terminated native pathname; the CString outlives the call"
)]
fn file_url(path: &Path) -> Result<Retained<NSURL>, String> {
    if !path.is_absolute() {
        return Err("file action requires an absolute native path".to_owned());
    }
    let is_directory = path.is_dir();
    let bytes =
        CString::new(path.as_os_str().as_bytes()).map_err(|_| "native pathname contains NUL".to_owned())?;
    let pointer = NonNull::new(bytes.as_ptr().cast_mut()).ok_or("native pathname unavailable")?;
    // SAFETY: CString owns a NUL-terminated buffer during this synchronous call; Foundation copies it.
    Ok(unsafe {
        NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(pointer, is_directory, None)
    })
}

#[allow(
    unsafe_code,
    reason = "Foundation owns its NUL-terminated filesystem representation while the NSURL is retained"
)]
fn native_path(url: &NSURL) -> PathBuf {
    // SAFETY: the pointer remains valid for the live NSURL and is documented as NUL-terminated.
    let bytes = unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) }.to_bytes();
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

pub fn move_to_trash(path: &Path) -> Result<PathBuf, String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|value| value.file_type().is_file()) {
        return Err("the selected source is not an available regular file".to_owned());
    }
    let url = file_url(path)?;
    let mut resulting = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut resulting))
        .map_err(|_| "the system could not move the selected file to trash".to_owned())?;
    resulting
        .as_deref()
        .map(native_path)
        .ok_or_else(|| "the system did not return a trash receipt".to_owned())
}

pub fn restore(trashed: &Path, original: &Path) -> Result<(), String> {
    let source = file_url(trashed)?;
    let target = file_url(original)?;
    NSFileManager::defaultManager()
        .moveItemAtURL_toURL_error(&source, &target)
        .map_err(|_| "the file could not be restored; its destination may already be occupied".to_owned())
}

pub fn trash_directory_for(path: &Path) -> Result<PathBuf, String> {
    use objc2_foundation::{NSSearchPathDirectory, NSSearchPathDomainMask};
    let source = file_url(path.parent().ok_or("source parent is unavailable")?)?;
    NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(
            NSSearchPathDirectory::TrashDirectory,
            NSSearchPathDomainMask::UserDomainMask,
            Some(&source),
            true,
        )
        .map(|url| native_path(&url))
        .map_err(|_| "the system trash directory is unavailable".to_owned())
}

/// Private persistent file reference; never returned to the `WebView` or diagnostic logs.
pub fn recovery_bookmark(path: &Path) -> Result<Vec<u8>, String> {
    use objc2_foundation::NSURLBookmarkCreationOptions;
    file_url(path)?
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithoutImplicitSecurityScope,
            None,
            None,
        )
        .map(|data| data.to_vec())
        .map_err(|_| "the selected file could not be bookmarked for recovery".to_owned())
}

#[allow(
    unsafe_code,
    reason = "Foundation accepts a null stale-output pointer; the NSData remains live through synchronous resolution"
)]
pub fn resolve_recovery_bookmark(bytes: &[u8]) -> Result<PathBuf, String> {
    use objc2_foundation::{NSData, NSURLBookmarkResolutionOptions};
    let data = NSData::with_bytes(bytes);
    // SAFETY: a null optional output pointer is supported; all input objects outlive the call.
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithoutUI
                | NSURLBookmarkResolutionOptions::WithoutMounting
                | NSURLBookmarkResolutionOptions::WithoutImplicitStartAccessing,
            None,
            std::ptr::null_mut(),
        )
    }
    .map_err(|_| "the original file recovery bookmark is unavailable".to_owned())?;
    Ok(native_path(&url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::{NSSearchPathDirectory, NSSearchPathDomainMask};
    use std::io::Write as _;
    #[test]
    fn restore_refuses_files_directories_and_dangling_links() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::{MetadataExt as _, symlink};
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("owned-source.png");
        std::fs::write(&source, b"owned source")?;
        let original = std::fs::metadata(&source)?;
        let file = directory.path().join("occupied-file.png");
        std::fs::write(&file, b"owned collision")?;
        assert!(restore(&source, &file).is_err());
        assert_eq!(std::fs::read(&file)?, b"owned collision");
        let folder = directory.path().join("occupied-directory");
        std::fs::create_dir(&folder)?;
        assert!(restore(&source, &folder).is_err());
        let link = directory.path().join("occupied-link");
        let absent = directory.path().join("absent.png");
        symlink(&absent, &link)?;
        assert!(restore(&source, &link).is_err());
        assert_eq!(std::fs::read_link(&link)?, absent);
        assert_eq!(std::fs::read(&source)?, b"owned source");
        assert!(restore(&source, Path::new("relative.png")).is_err());
        let target = directory.path().join("restored.png");
        restore(&source, &target)?;
        let restored = std::fs::metadata(&target)?;
        assert_eq!(restored.ino(), original.ino());
        assert_eq!(restored.modified()?, original.modified()?);
        assert_eq!(std::fs::read(&target)?, b"owned source");
        assert!(!source.exists());
        Ok(())
    }
    #[test]
    fn directory_urls_preserve_the_native_directory_hint() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        assert!(file_url(directory.path())?.hasDirectoryPath());
        let source = directory.path().join("owned.png");
        std::fs::write(&source, b"owned URL fixture")?;
        assert!(!file_url(&source)?.hasDirectoryPath());
        Ok(())
    }
    #[test]
    fn native_trash_receipts_distinguish_same_names_and_restore_without_overwrite()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source_url = file_url(directory.path())?;
        let trash_url = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::TrashDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&source_url),
                true,
            )
            .map_err(|_| "fixture trash directory unavailable")?;
        // Prepare an owned pre-existing collision directly; only the operation under test calls trashItem.
        // NamedTempFile uses create_new and removes only this fixture, never an existing user item.
        let mut collision = tempfile::Builder::new()
            .prefix("iv-owned-trash-collision-")
            .suffix(".png")
            .tempfile_in(native_path(&trash_url))?;
        collision.write_all(b"owned fixture one")?;
        let name = collision.path().file_name().ok_or("missing fixture name")?;
        let one = directory.path().join(name);
        std::fs::write(&one, b"owned fixture two")?;
        let bookmark = recovery_bookmark(&one)?;
        let receipt_one = move_to_trash(&one)?;
        assert_eq!(resolve_recovery_bookmark(&bookmark)?, receipt_one);
        assert_ne!(receipt_one, collision.path());
        assert!(!one.exists());
        assert_eq!(std::fs::read(collision.path())?, b"owned fixture one");
        std::fs::write(&one, b"new file at original path")?;
        assert!(restore(&receipt_one, &one).is_err());
        assert_eq!(std::fs::read(&one)?, b"new file at original path");
        assert_eq!(std::fs::read(&receipt_one)?, b"owned fixture two");
        std::fs::remove_file(&one)?;
        restore(&receipt_one, &one)?;
        assert_eq!(std::fs::read(&one)?, b"owned fixture two");
        Ok(())
    }
}
