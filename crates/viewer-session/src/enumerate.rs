use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use atlas_native_path_key::{NativePathKey, NativePathKeyError, NativePathPlatform};
use thiserror::Error;

use crate::ids::ContentItemId;
use crate::order::cmp_natural_file_names;

/// Direct-folder listing of image candidates plus the explicitly opened file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectFolderListing {
    pub folder_path_key: NativePathKey,
    pub entries: Vec<FolderEntry>,
}

/// One direct child of a folder session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    pub item_id: ContentItemId,
    pub path_key: NativePathKey,
    pub file_name: Vec<u8>,
    pub opened: bool,
}

/// Cooperative cancellation for name-first enumeration.
#[derive(Debug, Clone, Default)]
pub struct EnumerationCancellation {
    cancelled: Arc<AtomicBool>,
}

impl EnumerationCancellation {
    /// Marks the enumeration cancelled. Returns whether this call performed the transition.
    #[must_use]
    pub fn cancel(&self) -> bool {
        !self.cancelled.swap(true, Ordering::AcqRel)
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Failure while listing a folder without decoding image bytes.
#[derive(Debug, Error)]
pub enum EnumerateError {
    #[error("opened path is not absolute")]
    NotAbsolute,
    #[error("opened path has no parent directory")]
    MissingParent,
    #[error("opened path is not a file")]
    NotAFile,
    #[error("enumeration cancelled")]
    Cancelled,
    #[error(transparent)]
    NativePath(#[from] NativePathKeyError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Lists image candidates that share the opened file's immediate parent directory.
///
/// Subdirectories, directory links, hidden files, and non-candidate siblings are omitted.
/// The explicitly opened file is always retained, even without a recognised extension.
///
/// # Errors
///
/// Returns an error when the path is not an absolute file, the parent cannot be listed, a native
/// path key cannot be encoded, or cancellation wins.
pub fn enumerate_direct_siblings(
    opened: &Path,
    include_hidden: bool,
    cancellation: &EnumerationCancellation,
) -> Result<DirectFolderListing, EnumerateError> {
    if cancellation.is_cancelled() {
        return Err(EnumerateError::Cancelled);
    }
    if !opened.is_absolute() {
        return Err(EnumerateError::NotAbsolute);
    }
    let metadata = std::fs::symlink_metadata(opened)?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(EnumerateError::NotAFile);
    }
    let parent = opened.parent().ok_or(EnumerateError::MissingParent)?;
    let folder_path_key = NativePathKey::from_absolute_path(parent)?;
    let opened_key = NativePathKey::from_absolute_path(opened)?;
    let opened_name = opened_key.file_name_payload()?.to_vec();
    let mut listing = enumerate_direct_folder(parent, include_hidden, cancellation)?;
    if listing.entries.iter().any(|entry| entry.path_key == opened_key) {
        for entry in &mut listing.entries {
            entry.opened = entry.path_key == opened_key;
        }
    } else {
        listing.entries.push(FolderEntry {
            item_id: ContentItemId::new(),
            path_key: opened_key,
            file_name: opened_name,
            opened: true,
        });
    }
    listing.folder_path_key = folder_path_key;
    sort_entries(&mut listing.entries);
    Ok(listing)
}

/// Returns whether `path` looks like a direct image candidate from its native file name.
#[must_use]
pub fn path_is_image_candidate(path: &Path) -> bool {
    let Ok(key) = NativePathKey::from_absolute_path(path) else {
        return false;
    };
    let Ok(name) = key.file_name_payload() else {
        return false;
    };
    has_image_candidate_extension(name, key.platform())
}

/// Lists image candidates directly inside `folder` without recursion or EXIF.
///
/// # Errors
///
/// Returns an error when the folder cannot be listed, a native path key cannot be encoded, or
/// cancellation wins.
pub fn enumerate_direct_folder(
    folder: &Path,
    include_hidden: bool,
    cancellation: &EnumerationCancellation,
) -> Result<DirectFolderListing, EnumerateError> {
    if cancellation.is_cancelled() {
        return Err(EnumerateError::Cancelled);
    }
    if !folder.is_absolute() {
        return Err(EnumerateError::NotAbsolute);
    }
    let folder_path_key = NativePathKey::from_absolute_path(folder)?;
    let mut entries = Vec::new();
    for child in std::fs::read_dir(folder)? {
        if cancellation.is_cancelled() {
            return Err(EnumerateError::Cancelled);
        }
        let child = child?;
        let file_type = child.file_type()?;
        if file_type.is_symlink() || file_type.is_dir() || !file_type.is_file() {
            continue;
        }
        let path = child.path();
        let path_key = NativePathKey::from_absolute_path(&path)?;
        if path_key.parent()? != Some(folder_path_key.clone()) {
            continue;
        }
        let file_name = path_key.file_name_payload()?.to_vec();
        if !include_hidden && is_hidden_file_name(&file_name, path_key.platform()) {
            continue;
        }
        if !has_image_candidate_extension(&file_name, path_key.platform()) {
            continue;
        }
        entries.push(FolderEntry {
            item_id: ContentItemId::new(),
            path_key,
            file_name,
            opened: false,
        });
    }
    sort_entries(&mut entries);
    Ok(DirectFolderListing {
        folder_path_key,
        entries,
    })
}

fn sort_entries(entries: &mut [FolderEntry]) {
    entries.sort_by(|left, right| {
        cmp_natural_file_names(&left.file_name, &right.file_name)
            .then_with(|| left.path_key.cmp(&right.path_key))
    });
}

fn is_hidden_file_name(file_name: &[u8], platform: NativePathPlatform) -> bool {
    match platform {
        NativePathPlatform::Unix => file_name.starts_with(b"."),
        NativePathPlatform::Windows => file_name.len() >= 2 && file_name[0] == b'.' && file_name[1] == 0,
    }
}

fn has_image_candidate_extension(file_name: &[u8], platform: NativePathPlatform) -> bool {
    let Some(mut extension) = extension_bytes(file_name, platform) else {
        return false;
    };
    for byte in &mut extension {
        byte.make_ascii_lowercase();
    }
    matches!(
        extension.as_slice(),
        b"apng"
            | b"avif"
            | b"bmp"
            | b"dds"
            | b"dng"
            | b"exr"
            | b"ff"
            | b"gif"
            | b"hdr"
            | b"heic"
            | b"heics"
            | b"heif"
            | b"hif"
            | b"ico"
            | b"jfif"
            | b"j2c"
            | b"j2k"
            | b"jpeg"
            | b"jpg"
            | b"jpg2"
            | b"jp2"
            | b"jpc"
            | b"jpf"
            | b"jxl"
            | b"cr2"
            | b"cr3"
            | b"nef"
            | b"nrw"
            | b"arw"
            | b"sr2"
            | b"srf"
            | b"raf"
            | b"orf"
            | b"rw2"
            | b"pef"
            | b"srw"
            | b"pam"
            | b"pbm"
            | b"pgm"
            | b"png"
            | b"pnm"
            | b"ppm"
            | b"psb"
            | b"psd"
            | b"qoi"
            | b"svg"
            | b"svgz"
            | b"tga"
            | b"tif"
            | b"tiff"
            | b"webp"
    )
}

/// Best-effort media type from a native file-name payload, without opening the file.
#[must_use]
pub fn image_candidate_media_type(file_name: &[u8], platform: NativePathPlatform) -> &'static str {
    let Some(mut extension) = extension_bytes(file_name, platform) else {
        return "application/octet-stream";
    };
    for byte in &mut extension {
        byte.make_ascii_lowercase();
    }
    match extension.as_slice() {
        b"svg" | b"svgz" => "image/svg+xml",
        b"png" | b"apng" => "image/png",
        b"jpg" | b"jpeg" | b"jfif" => "image/jpeg",
        b"webp" => "image/webp",
        b"gif" => "image/gif",
        b"bmp" => "image/bmp",
        b"tif" | b"tiff" => "image/tiff",
        b"avif" => "image/avif",
        b"jxl" => "image/jxl",
        b"heic" | b"heics" => "image/heic",
        b"heif" | b"hif" => "image/heif",
        b"psd" | b"psb" => "image/vnd.adobe.photoshop",
        b"jp2" | b"jpg2" | b"jpf" => "image/jp2",
        b"j2k" | b"j2c" | b"jpc" => "image/j2c",
        _ => "application/octet-stream",
    }
}

fn extension_bytes(file_name: &[u8], platform: NativePathPlatform) -> Option<Vec<u8>> {
    match platform {
        NativePathPlatform::Unix => {
            let dot = file_name.iter().rposition(|byte| *byte == b'.')?;
            if dot == 0 || dot + 1 == file_name.len() {
                return None;
            }
            Some(file_name[dot + 1..].to_vec())
        }
        NativePathPlatform::Windows => {
            if !file_name.len().is_multiple_of(2) {
                return None;
            }
            let units = file_name
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>();
            let dot = units.iter().rposition(|unit| *unit == u16::from(b'.'))?;
            if dot == 0 || dot + 1 == units.len() {
                return None;
            }
            units[dot + 1..]
                .iter()
                .map(|unit| u8::try_from(*unit).ok())
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{
        EnumerateError, EnumerationCancellation, enumerate_direct_siblings, image_candidate_media_type,
    };
    use atlas_native_path_key::NativePathPlatform;

    fn write_file(path: &Path) -> Result<(), EnumerateError> {
        fs::write(path, b"not-decoded")?;
        Ok(())
    }

    #[test]
    fn lists_only_direct_image_siblings() -> Result<(), EnumerateError> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        let nested = root_path.join("child");
        let sibling_dir = root_path.join("cousin");
        fs::create_dir_all(&nested)?;
        fs::create_dir_all(&sibling_dir)?;
        write_file(&root_path.join("2.jpg"))?;
        write_file(&root_path.join("10.jpg"))?;
        write_file(&root_path.join("notes.txt"))?;
        write_file(&nested.join("nested.jpg"))?;
        write_file(&sibling_dir.join("outside.jpg"))?;
        let opened = root_path.join("10.jpg");
        let listing = enumerate_direct_siblings(&opened, false, &EnumerationCancellation::default())?;
        let names: Vec<Vec<u8>> = listing
            .entries
            .iter()
            .map(|entry| entry.file_name.clone())
            .collect();
        assert_eq!(names, vec![b"2.jpg".to_vec(), b"10.jpg".to_vec()]);
        assert!(
            listing
                .entries
                .iter()
                .any(|entry| entry.opened && entry.file_name == b"10.jpg")
        );
        Ok(())
    }

    #[test]
    fn lists_svg_and_svgz_as_image_siblings() -> Result<(), EnumerateError> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        write_file(&root_path.join("icon.svg"))?;
        write_file(&root_path.join("icon.svgz"))?;
        write_file(&root_path.join("notes.txt"))?;
        let listing = enumerate_direct_siblings(
            &root_path.join("icon.svg"),
            false,
            &EnumerationCancellation::default(),
        )?;
        let names: Vec<&[u8]> = listing
            .entries
            .iter()
            .map(|entry| entry.file_name.as_slice())
            .collect();
        assert_eq!(names, vec![b"icon.svg".as_slice(), b"icon.svgz".as_slice()]);
        assert_eq!(
            image_candidate_media_type(b"icon.svg", NativePathPlatform::Unix),
            "image/svg+xml"
        );
        assert_eq!(
            image_candidate_media_type(b"icon.svgz", NativePathPlatform::Unix),
            "image/svg+xml"
        );
        Ok(())
    }

    #[test]
    fn last_image_has_no_following_sibling_in_order() -> Result<(), EnumerateError> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        write_file(&root_path.join("a.jpg"))?;
        write_file(&root_path.join("z.jpg"))?;
        let listing = enumerate_direct_siblings(
            &root_path.join("z.jpg"),
            false,
            &EnumerationCancellation::default(),
        )?;
        assert_eq!(
            listing.entries.last().map(|entry| entry.file_name.as_slice()),
            Some(b"z.jpg".as_slice())
        );
        Ok(())
    }

    #[test]
    fn skips_directory_symlinks_and_hidden_files() -> Result<(), EnumerateError> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        let outside = tempfile::tempdir()?;
        let outside_path = outside.path().canonicalize()?;
        write_file(&root_path.join("visible.jpg"))?;
        write_file(&root_path.join(".secret.jpg"))?;
        write_file(&outside_path.join("escaped.jpg"))?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside_path, root_path.join("link-dir"))?;
        let listing = enumerate_direct_siblings(
            &root_path.join("visible.jpg"),
            false,
            &EnumerationCancellation::default(),
        )?;
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].file_name, b"visible.jpg");
        Ok(())
    }

    #[test]
    fn cancel_during_listing_does_not_yield_a_partial_order() -> Result<(), EnumerateError> {
        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        write_file(&root_path.join("a.jpg"))?;
        let cancellation = EnumerationCancellation::default();
        assert!(cancellation.cancel());
        let error = enumerate_direct_siblings(&root_path.join("a.jpg"), false, &cancellation);
        assert!(matches!(error, Err(EnumerateError::Cancelled)));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_utf8_file_identity_when_the_filesystem_allows_it() -> Result<(), EnumerateError> {
        use std::ffi::OsString;
        use std::io::ErrorKind;
        use std::os::unix::ffi::OsStringExt;

        let root = tempfile::tempdir()?;
        let root_path = root.path().canonicalize()?;
        let odd = root_path.join(OsString::from_vec(vec![b'a', 0xff, b'.', b'j', b'p', b'g']));
        match write_file(&odd) {
            Ok(()) => {}
            Err(EnumerateError::Io(error))
                if error.kind() == ErrorKind::InvalidInput || error.raw_os_error() == Some(92) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        }
        write_file(&root_path.join("b.jpg"))?;
        let listing = enumerate_direct_siblings(&odd, false, &EnumerationCancellation::default())?;
        assert_eq!(listing.entries.len(), 2);
        let opened_entry = listing
            .entries
            .iter()
            .find(|entry| entry.opened)
            .ok_or(EnumerateError::NotAFile)?;
        assert_eq!(opened_entry.path_key.to_path_buf()?, odd);
        Ok(())
    }
}
