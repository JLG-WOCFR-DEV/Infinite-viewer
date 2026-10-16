//! Native clipboard operations. Image bytes never cross the `WebView` boundary.

use std::borrow::Cow;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use arboard::{Clipboard, ImageData};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ClipboardError {
    #[error("The system clipboard is unavailable")]
    Unavailable,
    #[error("The decoded image has invalid dimensions or RGBA data")]
    InvalidImage,
    #[error("The clipboard file must be an absolute regular file")]
    InvalidFile,
}

// Retain the owner on Linux/X11 so pasted data survives the command returning.
static CLIPBOARD: OnceLock<Mutex<Option<Clipboard>>> = OnceLock::new();

fn with_clipboard<T>(
    operation: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, ClipboardError> {
    let mut clipboard = CLIPBOARD
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| ClipboardError::Unavailable)?;
    if clipboard.is_none() {
        *clipboard = Some(Clipboard::new().map_err(|_| ClipboardError::Unavailable)?);
    }
    operation(clipboard.as_mut().ok_or(ClipboardError::Unavailable)?).map_err(|_| ClipboardError::Unavailable)
}

/// Copies UTF-8 text to the system clipboard.
///
/// # Errors
/// Returns an error if the system clipboard cannot be opened or written.
pub fn copy_text(text: &str) -> Result<(), ClipboardError> {
    with_clipboard(|clipboard| clipboard.set_text(text))
}

/// Copies a native file reference, suitable for pasting into a file manager.
///
/// # Errors
/// Returns an error for a missing/relative file or an unavailable clipboard.
pub fn copy_file(path: &Path) -> Result<(), ClipboardError> {
    if !path.is_absolute() || !path.is_file() {
        return Err(ClipboardError::InvalidFile);
    }
    with_clipboard(|clipboard| clipboard.set().file_list(&[path]))
}

fn image_dimensions(width: u32, height: u32, byte_len: usize) -> Result<(usize, usize), ClipboardError> {
    let width = usize::try_from(width).map_err(|_| ClipboardError::InvalidImage)?;
    let height = usize::try_from(height).map_err(|_| ClipboardError::InvalidImage)?;
    let expected = width.checked_mul(height).and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(byte_len) {
        return Err(ClipboardError::InvalidImage);
    }
    Ok((width, height))
}

/// Copies a complete, oriented sRGB RGBA image to the system clipboard.
///
/// # Errors
/// Returns an error for inconsistent RGBA data or an unavailable clipboard.
pub fn copy_image(width: u32, height: u32, rgba: &[u8]) -> Result<(), ClipboardError> {
    let (width, height) = image_dimensions(width, height, rgba.len())?;
    with_clipboard(|clipboard| {
        clipboard.set_image(ImageData {
            width,
            height,
            bytes: Cow::Borrowed(rgba),
        })
    })
}

/// Opaque native clipboard backup for reversible local interaction tests.
pub struct ClipboardSnapshot(ClipboardContents);

enum ClipboardContents {
    Files(Vec<std::path::PathBuf>),
    Image(ImageData<'static>),
    Text(String),
    Empty,
}

/// Saves the supported native clipboard representation without exposing it to the `WebView`.
///
/// # Errors
/// Returns an error if the clipboard cannot be opened.
pub fn save_snapshot() -> Result<ClipboardSnapshot, ClipboardError> {
    with_clipboard(|clipboard| {
        let contents = clipboard
            .get()
            .file_list()
            .map(ClipboardContents::Files)
            .or_else(|_| clipboard.get_image().map(ClipboardContents::Image))
            .or_else(|_| clipboard.get_text().map(ClipboardContents::Text))
            .unwrap_or(ClipboardContents::Empty);
        Ok(ClipboardSnapshot(contents))
    })
}

/// Restores a previously saved native clipboard representation.
///
/// # Errors
/// Returns an error if the clipboard cannot be written.
pub fn restore_snapshot(snapshot: ClipboardSnapshot) -> Result<(), ClipboardError> {
    with_clipboard(|clipboard| match snapshot.0 {
        ClipboardContents::Files(files) => clipboard.set().file_list(&files),
        ClipboardContents::Image(image) => clipboard.set_image(image),
        ClipboardContents::Text(text) => clipboard.set_text(text),
        ClipboardContents::Empty => clipboard.clear(),
    })
}

/// Metadata-only observations used by native clipboard interaction tests.
pub struct ClipboardObservation {
    pub name_matches: bool,
    pub file_matches: bool,
    pub image_dimensions: Option<(usize, usize)>,
}

/// Checks the native clipboard against a selected file, without returning its content.
///
/// # Errors
/// Returns an error if the clipboard cannot be opened.
pub fn observe(path: &Path) -> Result<ClipboardObservation, ClipboardError> {
    with_clipboard(|clipboard| {
        let name_matches = path.file_name().is_some_and(|name| {
            clipboard
                .get_text()
                .is_ok_and(|text| text == name.to_string_lossy())
        });
        let file_matches = clipboard.get().file_list().is_ok_and(|files| files == [path]);
        let image_dimensions = clipboard
            .get_image()
            .ok()
            .map(|image| (image.width, image.height));
        Ok(ClipboardObservation {
            name_matches,
            file_matches,
            image_dimensions,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::image_dimensions;

    #[test]
    fn validates_exact_rgba_dimensions_before_touching_clipboard() {
        assert_eq!(image_dimensions(3, 2, 24).ok(), Some((3, 2)));
        assert!(image_dimensions(3, 2, 23).is_err());
        assert!(image_dimensions(0, 2, 0).is_err());
        assert!(image_dimensions(u32::MAX, u32::MAX, 4).is_err());
    }
}
