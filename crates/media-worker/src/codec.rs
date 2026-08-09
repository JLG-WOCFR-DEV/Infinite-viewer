use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use atlas_media_protocol::{ColorSpace, ImageBufferDescriptor, ImageMetadata, MediaSource, PixelFormat};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("media I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),
    #[error("unsupported image format for {0}")]
    UnsupportedFormat(String),
    #[error("preview edge must be greater than zero")]
    InvalidPreviewEdge,
    #[error("source byte size changed: expected {expected}, found {actual}")]
    SourceSizeChanged { expected: u64, actual: u64 },
    #[error("source modification time changed: expected {expected}, found {actual}")]
    SourceModified { expected: i64, actual: i64 },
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

/// Reads validated metadata without decoding the complete image payload.
///
/// # Errors
///
/// Returns an error when the source changed, file access or decoding fails, the format is
/// unsupported, or its timestamp cannot be represented by the media protocol.
pub fn inspect_source(source: &MediaSource) -> Result<ImageMetadata, CodecError> {
    let path = Path::new(&source.path);
    let file_metadata = validated_file_metadata(path, source)?;
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader
        .format()
        .ok_or_else(|| CodecError::UnsupportedFormat(source.path.clone()))?;
    ensure_supported(format, path)?;
    let mut decoder = reader.into_decoder()?;
    let (source_width, source_height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (display_width, display_height) = oriented_dimensions(source_width, source_height, orientation);

    Ok(ImageMetadata {
        media_type: media_type(format, path)?.to_owned(),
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

    let path = Path::new(&source.path);
    let file_metadata = validated_file_metadata(path, source)?;
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader
        .format()
        .ok_or_else(|| CodecError::UnsupportedFormat(source.path.clone()))?;
    ensure_supported(format, path)?;
    let mut decoder = reader.into_decoder()?;
    let (source_width, source_height) = decoder.dimensions();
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
            media_type: media_type(format, path)?.to_owned(),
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

fn validated_file_metadata(path: &Path, source: &MediaSource) -> Result<fs::Metadata, CodecError> {
    let metadata = fs::metadata(path)?;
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
    Ok(metadata)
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

fn ensure_supported(format: ImageFormat, path: &Path) -> Result<(), CodecError> {
    match format {
        ImageFormat::Jpeg | ImageFormat::Png => Ok(()),
        _ => Err(CodecError::UnsupportedFormat(path.display().to_string())),
    }
}

fn media_type(format: ImageFormat, path: &Path) -> Result<&'static str, CodecError> {
    match format {
        ImageFormat::Jpeg => Ok("image/jpeg"),
        ImageFormat::Png => Ok("image/png"),
        _ => Err(CodecError::UnsupportedFormat(path.display().to_string())),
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
    use image::{ImageBuffer, ImageFormat, Rgba};
    use tempfile::tempdir;

    use super::{decode_preview, inspect_source};

    #[test]
    fn inspects_and_decodes_png_without_exceeding_requested_edge() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("sample.png");
        let image = ImageBuffer::from_fn(640, 320, |x, y| {
            Rgba([(x % 255) as u8, (y % 255) as u8, 128, 255])
        });
        image.save_with_format(&path, ImageFormat::Png)?;
        let source = MediaSource {
            path: path.to_string_lossy().into_owned(),
            expected_byte_size: None,
            expected_modified_at_ms: None,
        };

        let metadata = inspect_source(&source)?;
        assert_eq!((metadata.source_width, metadata.source_height), (640, 320));
        assert_eq!(metadata.media_type, "image/png");

        let preview = decode_preview(&source, 320)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (320, 160));
        assert_eq!(preview.rgba.len(), 320 * 160 * 4);
        Ok(())
    }
}
