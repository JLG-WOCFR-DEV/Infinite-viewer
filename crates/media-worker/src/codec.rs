use std::fs::{self, OpenOptions};
use std::io::BufReader;
use std::time::UNIX_EPOCH;

use atlas_media_protocol::{
    ColorSpace, ImageBufferDescriptor, ImageMetadata, MAX_PREVIEW_EDGE, MediaSource, PixelFormat,
};
use atlas_native_file_id::{NativeFileIdProbe, probe_file};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("media I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),
    #[error("unsupported image format")]
    UnsupportedFormat,
    #[error("preview edge must be greater than zero")]
    InvalidPreviewEdge,
    #[error("preview edge exceeds the worker limit")]
    PreviewEdgeTooLarge,
    #[error("source file exceeds the worker byte limit")]
    SourceTooLarge,
    #[error("source image exceeds the worker pixel limit")]
    SourcePixelsTooLarge,
    #[error("source byte size changed: expected {expected}, found {actual}")]
    SourceSizeChanged { expected: u64, actual: u64 },
    #[error("source modification time changed: expected {expected}, found {actual}")]
    SourceModified { expected: i64, actual: i64 },
    #[error("source native file identity changed")]
    SourceIdentityChanged,
    #[error("source native file identity is no longer available")]
    SourceIdentityUnavailable,
    #[error("source is not a regular file")]
    SourceNotRegularFile,
    #[error("source timestamp does not fit into the protocol range")]
    TimestampOverflow,
    #[error("preview stride does not fit into u32")]
    StrideOverflow,
}

#[derive(Debug)]
pub struct DecodedPreview {
    pub metadata: ImageMetadata,
    pub descriptor: ImageBufferDescriptor,
    pub rgba: Vec<u8>,
}

const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_SOURCE_PIXELS: u64 = 250_000_000;

/// Reads validated metadata without decoding the complete image payload.
///
/// # Errors
///
/// Returns an error when the source changed, file access or decoding fails, the format is
/// unsupported, or its timestamp cannot be represented by the media protocol.
pub fn inspect_source(source: &MediaSource) -> Result<ImageMetadata, CodecError> {
    let (file, file_metadata) = open_validated_source(source)?;
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let format = reader.format().ok_or(CodecError::UnsupportedFormat)?;
    ensure_supported(format)?;
    let mut decoder = reader.into_decoder()?;
    let (source_width, source_height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (display_width, display_height) = oriented_dimensions(source_width, source_height, orientation);

    Ok(ImageMetadata {
        media_type: media_type(format)?.to_owned(),
        source_width,
        source_height,
        display_width,
        display_height,
        orientation: orientation.to_exif(),
        byte_size: file_metadata.len(),
        modified_at_ms: modified_at_ms(&file_metadata)?,
    })
}

/// Decodes and orients an RGBA preview bounded by `max_edge`.
///
/// # Errors
///
/// Returns an error when the edge is zero, the source changed, file access or decoding fails, the
/// format is unsupported, or derived metadata exceeds protocol limits.
pub fn decode_preview(source: &MediaSource, max_edge: u16) -> Result<DecodedPreview, CodecError> {
    if max_edge == 0 {
        return Err(CodecError::InvalidPreviewEdge);
    }
    if max_edge > MAX_PREVIEW_EDGE {
        return Err(CodecError::PreviewEdgeTooLarge);
    }

    let (file, file_metadata) = open_validated_source(source)?;
    let reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let format = reader.format().ok_or(CodecError::UnsupportedFormat)?;
    ensure_supported(format)?;
    let mut decoder = reader.into_decoder()?;
    let (source_width, source_height) = decoder.dimensions();
    ensure_source_pixels(source_width, source_height)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);

    let preview = image
        .thumbnail(u32::from(max_edge), u32::from(max_edge))
        .to_rgba8();
    let (width, height) = preview.dimensions();
    let stride_bytes = width.checked_mul(4).ok_or(CodecError::StrideOverflow)?;
    let rgba = preview.into_raw();
    let content_hash = format!("blake3:{}", blake3::hash(&rgba).to_hex());

    Ok(DecodedPreview {
        metadata: ImageMetadata {
            media_type: media_type(format)?.to_owned(),
            source_width,
            source_height,
            display_width: image.width(),
            display_height: image.height(),
            orientation: orientation.to_exif(),
            byte_size: file_metadata.len(),
            modified_at_ms: modified_at_ms(&file_metadata)?,
        },
        descriptor: ImageBufferDescriptor {
            width,
            height,
            stride_bytes,
            pixel_format: PixelFormat::Rgba8Unorm,
            color_space: ColorSpace::Srgb,
            content_hash,
        },
        rgba,
    })
}

fn open_validated_source(source: &MediaSource) -> Result<(fs::File, fs::Metadata), CodecError> {
    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| CodecError::SourceIdentityUnavailable)?;
    let file = open_source_without_following_final_link(&path)?;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(CodecError::SourceNotRegularFile);
    }
    if metadata.len() > MAX_SOURCE_BYTES {
        return Err(CodecError::SourceTooLarge);
    }
    if let Some(expected) = source.expected_file_id() {
        let expected = expected
            .to_key()
            .map_err(|_| CodecError::SourceIdentityUnavailable)?;
        match probe_file(&file).map_err(|_| CodecError::SourceIdentityUnavailable)? {
            NativeFileIdProbe::Supported(actual) if actual == expected => {}
            NativeFileIdProbe::Supported(_) => return Err(CodecError::SourceIdentityChanged),
            NativeFileIdProbe::Unsupported(_) => return Err(CodecError::SourceIdentityUnavailable),
        }
    }
    if let Some(expected) = source.expected_byte_size
        && metadata.len() != expected
    {
        return Err(CodecError::SourceSizeChanged {
            expected,
            actual: metadata.len(),
        });
    }

    let modified_at = modified_at_ms(&metadata)?;
    if let (Some(expected), Some(actual)) = (source.expected_modified_at_ms, modified_at)
        && expected != actual
    {
        return Err(CodecError::SourceModified { expected, actual });
    }
    Ok((file, metadata))
}

fn ensure_source_pixels(width: u32, height: u32) -> Result<(), CodecError> {
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(CodecError::SourcePixelsTooLarge)?;
    if pixels > MAX_SOURCE_PIXELS {
        return Err(CodecError::SourcePixelsTooLarge);
    }
    Ok(())
}

#[cfg(unix)]
fn open_source_without_following_final_link(path: &std::path::Path) -> Result<fs::File, std::io::Error> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(windows)]
fn open_source_without_following_final_link(path: &std::path::Path) -> Result<fs::File, std::io::Error> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open_source_without_following_final_link(path: &std::path::Path) -> Result<fs::File, std::io::Error> {
    OpenOptions::new().read(true).open(path)
}

fn modified_at_ms(metadata: &fs::Metadata) -> Result<Option<i64>, CodecError> {
    let Ok(modified) = metadata.modified() else {
        return Ok(None);
    };
    let Ok(duration) = modified.duration_since(UNIX_EPOCH) else {
        return Ok(None);
    };
    i64::try_from(duration.as_millis())
        .map(Some)
        .map_err(|_| CodecError::TimestampOverflow)
}

const fn ensure_supported(format: ImageFormat) -> Result<(), CodecError> {
    match format {
        ImageFormat::Jpeg | ImageFormat::Png => Ok(()),
        _ => Err(CodecError::UnsupportedFormat),
    }
}

const fn media_type(format: ImageFormat) -> Result<&'static str, CodecError> {
    match format {
        ImageFormat::Jpeg => Ok("image/jpeg"),
        ImageFormat::Png => Ok("image/png"),
        _ => Err(CodecError::UnsupportedFormat),
    }
}

const fn oriented_dimensions(width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        Orientation::NoTransforms
        | Orientation::Rotate180
        | Orientation::FlipHorizontal
        | Orientation::FlipVertical => (width, height),
    }
}

#[cfg(test)]
mod tests {
    use atlas_media_protocol::MediaSource;
    #[cfg(unix)]
    use atlas_native_file_id::{NativeFileIdProbe, probe_path};
    use image::{ImageBuffer, ImageFormat, Rgba};
    use tempfile::tempdir;

    use super::{CodecError, decode_preview, inspect_source};

    #[test]
    fn inspects_and_decodes_png_without_exceeding_requested_edge() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("sample.png");
        let image = ImageBuffer::from_fn(640, 320, |x, y| {
            Rgba([(x % 255) as u8, (y % 255) as u8, 128, 255])
        });
        image.save_with_format(&path, ImageFormat::Png)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!((metadata.source_width, metadata.source_height), (640, 320));
        assert_eq!(metadata.media_type, "image/png");

        let preview = decode_preview(&source, 320)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (320, 160));
        assert_eq!(preview.rgba.len(), 320 * 160 * 4);
        assert!(matches!(
            decode_preview(&source, atlas_media_protocol::MAX_PREVIEW_EDGE.saturating_add(1)),
            Err(CodecError::PreviewEdgeTooLarge)
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_final_symlink_even_when_it_targets_the_expected_file()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;

        let directory = tempdir()?;
        let target = directory.path().join("target.png");
        let link = directory.path().join("link.png");
        ImageBuffer::from_pixel(2, 2, Rgba([1_u8, 2, 3, 255])).save_with_format(&target, ImageFormat::Png)?;
        symlink(&target, &link)?;
        let NativeFileIdProbe::Supported(identity) = probe_path(&target)? else {
            return Ok(());
        };
        let source = MediaSource::from_absolute_path(&link, Some(&identity), None, None)?;
        assert!(matches!(inspect_source(&source), Err(CodecError::Io(_))));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_file_replaced_after_native_identity_was_captured() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        let replacement = directory.path().join("replacement.png");
        ImageBuffer::from_pixel(2, 2, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        ImageBuffer::from_pixel(3, 3, Rgba([3_u8, 2, 1, 255]))
            .save_with_format(&replacement, ImageFormat::Png)?;
        let NativeFileIdProbe::Supported(identity) = probe_path(&selected)? else {
            return Ok(());
        };
        let source = MediaSource::from_absolute_path(&selected, Some(&identity), None, None)?;
        let retired = directory.path().join("retired.png");
        std::fs::rename(&selected, retired)?;
        std::fs::rename(&replacement, selected)?;

        assert!(matches!(
            inspect_source(&source),
            Err(CodecError::SourceIdentityChanged)
        ));
        Ok(())
    }
}
