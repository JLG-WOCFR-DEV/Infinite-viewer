use std::fs::{self, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_jpeg2000_codec::MAX_JPEG2000_SOURCE_BYTES;
use atlas_media_protocol::{
    ColorSpace, ImageBufferDescriptor, ImageMetadata, MAX_PREVIEW_EDGE, MediaSource, PixelFormat,
};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdProbe, probe_file};
use atlas_psd_codec::MAX_PSD_SOURCE_BYTES;
use atlas_raw_preview_codec::{MAX_RAW_SOURCE_BYTES, RawFormat};
use image::metadata::Orientation;
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Rgba};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("media I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),
    #[error("AVIF decode error: {0}")]
    Avif(#[from] atlas_avif_codec::AvifCodecError),
    #[error("JPEG 2000 decode error: {0}")]
    Jpeg2000(#[from] atlas_jpeg2000_codec::Jpeg2000CodecError),
    #[error("RAW preview decode error: {0}")]
    Raw(#[from] atlas_raw_preview_codec::RawPreviewError),
    #[error("Photoshop composite decode error: {0}")]
    Psd(#[from] atlas_psd_codec::PsdCodecError),
    #[cfg(target_os = "macos")]
    #[error("macOS ImageIO decode error: {0}")]
    AppleImageIo(#[from] imageio::ImageError),
    #[cfg(any(windows, target_os = "linux"))]
    #[error("platform HEIF decode error: {0}")]
    PlatformHeif(#[from] atlas_platform_image_codec::HeifDecodeError),
    #[error("SVG decode error: {0}")]
    Svg(#[from] atlas_svg_codec::SvgDecodeError),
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
    #[error("source changed while it was being decoded")]
    SourceChangedDuringDecode,
    #[error("source native file identity is no longer available")]
    SourceIdentityUnavailable,
    #[error("source is not a regular file")]
    SourceNotRegularFile,
    #[error("source timestamp does not fit into the protocol range")]
    TimestampOverflow,
    #[error("preview stride does not fit into u32")]
    StrideOverflow,
    #[error("decoded image dimensions do not fit into u32")]
    DimensionOverflow,
    #[error("decoded image buffer is inconsistent with its dimensions")]
    InvalidDecodedBuffer,
    #[error("no usable embedded preview")]
    EmbeddedPreviewMissing,
    #[error("preview job was cancelled")]
    Cancelled,
}

#[derive(Debug)]
pub struct DecodedPreview {
    pub metadata: ImageMetadata,
    pub descriptor: ImageBufferDescriptor,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceFingerprint {
    file_id: Option<NativeFileIdKey>,
    byte_size: u64,
    modified_at: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetectedFormat {
    BuiltIn(ImageFormat),
    Avif,
    Jpeg2000(&'static str),
    JpegXl,
    Psd,
    Raw(RawFormat),
    Svg,
    Svgz,
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    PlatformHeif(&'static str),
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
    let (file, file_metadata, initial_fingerprint) = open_validated_source(source)?;
    let validation_file = file.try_clone()?;
    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| CodecError::SourceIdentityUnavailable)?;
    let (reader, format) = prepare_reader(file, &path)?;
    let (source_width, source_height, orientation) = inspect_dimensions(reader, format)?;
    let (display_width, display_height) = oriented_dimensions(source_width, source_height, orientation);
    validate_source_unchanged(source, &validation_file, &initial_fingerprint)?;

    Ok(ImageMetadata {
        media_type: format.media_type().to_owned(),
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
    decode_preview_with_cancel(source, max_edge, &AtomicBool::new(false))
}

/// Same as [`decode_preview`], aborting between phases when `cancel` is set.
///
/// # Errors
///
/// Returns [`CodecError::Cancelled`] when the job is abandoned after open, decode or resize,
/// before hashing and lease publication. Other errors match [`decode_preview`].
pub fn decode_preview_with_cancel(
    source: &MediaSource,
    max_edge: u16,
    cancel: &AtomicBool,
) -> Result<DecodedPreview, CodecError> {
    decode_preview_with_hooks(source, max_edge, || {}, cancel)
}

fn throw_if_cancelled(cancel: &AtomicBool) -> Result<(), CodecError> {
    if cancel.load(Ordering::Relaxed) {
        Err(CodecError::Cancelled)
    } else {
        Ok(())
    }
}

/// Decodes a usable embedded JPEG/RAW thumbnail without falling back to a full source decode.
///
/// # Errors
///
/// Returns [`CodecError::EmbeddedPreviewMissing`] when the source has no thumbnail whose long edge
/// is at least [`atlas_raw_preview_codec::MIN_USABLE_EMBEDDED_LONG_EDGE`]. Other errors match
/// [`decode_preview`].
pub fn extract_embedded_preview(source: &MediaSource, max_edge: u16) -> Result<DecodedPreview, CodecError> {
    extract_embedded_preview_with_hook(source, max_edge, || {})
}

fn extract_embedded_preview_with_hook(
    source: &MediaSource,
    max_edge: u16,
    before_revalidation: impl FnOnce(),
) -> Result<DecodedPreview, CodecError> {
    if max_edge == 0 {
        return Err(CodecError::InvalidPreviewEdge);
    }
    if max_edge > MAX_PREVIEW_EDGE {
        return Err(CodecError::PreviewEdgeTooLarge);
    }

    let (file, file_metadata, initial_fingerprint) = open_validated_source(source)?;
    let validation_file = file.try_clone()?;
    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| CodecError::SourceIdentityUnavailable)?;
    let (reader, format) = prepare_reader(file, &path)?;
    let (mut image, source_width, source_height, orientation) =
        extract_embedded_image(reader, format, max_edge)?;
    let (display_width, display_height) = oriented_dimensions(source_width, source_height, orientation);
    image.apply_orientation(orientation);

    let preview = image
        .thumbnail(u32::from(max_edge), u32::from(max_edge))
        .to_rgba8();
    let (width, height) = preview.dimensions();
    let stride_bytes = width.checked_mul(4).ok_or(CodecError::StrideOverflow)?;
    let rgba = preview.into_raw();
    let content_hash = format!("blake3:{}", blake3::hash(&rgba).to_hex());
    before_revalidation();
    validate_source_unchanged(source, &validation_file, &initial_fingerprint)?;

    Ok(DecodedPreview {
        metadata: ImageMetadata {
            media_type: format.media_type().to_owned(),
            source_width,
            source_height,
            display_width,
            display_height,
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

#[cfg(test)]
fn decode_preview_with_hook(
    source: &MediaSource,
    max_edge: u16,
    before_revalidation: impl FnOnce(),
) -> Result<DecodedPreview, CodecError> {
    decode_preview_with_hooks(source, max_edge, before_revalidation, &AtomicBool::new(false))
}

fn decode_preview_with_hooks(
    source: &MediaSource,
    max_edge: u16,
    before_revalidation: impl FnOnce(),
    cancel: &AtomicBool,
) -> Result<DecodedPreview, CodecError> {
    if max_edge == 0 {
        return Err(CodecError::InvalidPreviewEdge);
    }
    if max_edge > MAX_PREVIEW_EDGE {
        return Err(CodecError::PreviewEdgeTooLarge);
    }
    throw_if_cancelled(cancel)?;

    let (file, file_metadata, initial_fingerprint) = open_validated_source(source)?;
    throw_if_cancelled(cancel)?;
    let validation_file = file.try_clone()?;
    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| CodecError::SourceIdentityUnavailable)?;
    let (reader, format) = prepare_reader(file, &path)?;
    let (mut image, source_width, source_height, orientation) = decode_image(reader, format, max_edge)?;
    throw_if_cancelled(cancel)?;
    let (display_width, display_height) = oriented_dimensions(source_width, source_height, orientation);
    image.apply_orientation(orientation);

    let preview = image
        .thumbnail(u32::from(max_edge), u32::from(max_edge))
        .to_rgba8();
    throw_if_cancelled(cancel)?;
    let (width, height) = preview.dimensions();
    let stride_bytes = width.checked_mul(4).ok_or(CodecError::StrideOverflow)?;
    let rgba = preview.into_raw();
    let content_hash = format!("blake3:{}", blake3::hash(&rgba).to_hex());
    throw_if_cancelled(cancel)?;
    before_revalidation();
    validate_source_unchanged(source, &validation_file, &initial_fingerprint)?;

    Ok(DecodedPreview {
        metadata: ImageMetadata {
            media_type: format.media_type().to_owned(),
            source_width,
            source_height,
            display_width,
            display_height,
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

impl DetectedFormat {
    const fn media_type(self) -> &'static str {
        match self {
            Self::Avif => "image/avif",
            Self::Jpeg2000(media_type) => media_type,
            Self::JpegXl => "image/jxl",
            Self::Psd => "image/vnd.adobe.photoshop",
            Self::Raw(format) => format.media_type(),
            Self::Svg | Self::Svgz => "image/svg+xml",
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            Self::PlatformHeif(media_type) => media_type,
            Self::BuiltIn(format) => match format {
                ImageFormat::Bmp => "image/bmp",
                ImageFormat::Dds => "image/vnd-ms.dds",
                ImageFormat::Farbfeld => "image/x-farbfeld",
                ImageFormat::Gif => "image/gif",
                ImageFormat::Hdr => "image/vnd.radiance",
                ImageFormat::Ico => "image/x-icon",
                ImageFormat::Jpeg => "image/jpeg",
                ImageFormat::OpenExr => "image/x-exr",
                ImageFormat::Png => "image/png",
                ImageFormat::Pnm => "image/x-portable-anymap",
                ImageFormat::Qoi => "image/x-qoi",
                ImageFormat::Tga => "image/x-targa",
                ImageFormat::Tiff => "image/tiff",
                ImageFormat::WebP => "image/webp",
                _ => "application/octet-stream",
            },
        }
    }
}

type SourceReader = ImageReader<BufReader<fs::File>>;

static JPEG_XL_HOOK: OnceLock<()> = OnceLock::new();

fn register_jpeg_xl_decoder() {
    JPEG_XL_HOOK.get_or_init(|| {
        let _ = jxl_oxide::integration::register_image_decoding_hook();
    });
}

fn prepare_reader(
    mut file: fs::File,
    path: &std::path::Path,
) -> Result<(SourceReader, DetectedFormat), CodecError> {
    let mut prefix = [0_u8; 1_024];
    let prefix_len = file.read(&mut prefix)?;
    file.seek(SeekFrom::Start(0))?;
    register_jpeg_xl_decoder();
    let mut reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    let raw = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(RawFormat::from_extension);
    let format = if let Some(format) = raw {
        DetectedFormat::Raw(format)
    } else if is_jpeg2000_extension(path) || jpeg2000_media_type(&prefix[..prefix_len]).is_some() {
        DetectedFormat::Jpeg2000(
            jpeg2000_media_type(&prefix[..prefix_len]).ok_or(CodecError::UnsupportedFormat)?,
        )
    } else if has_extension(path, "psd") || has_extension(path, "psb") {
        DetectedFormat::Psd
    } else if let Some(format) = detect_svg_format(path, &prefix[..prefix_len]) {
        format
    } else {
        match reader.format() {
            Some(ImageFormat::Avif) => DetectedFormat::Avif,
            Some(format) => {
                ensure_supported(format)?;
                DetectedFormat::BuiltIn(format)
            }
            None if is_jpeg_xl_signature(&prefix[..prefix_len]) => DetectedFormat::JpegXl,
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            None if is_heif_signature(&prefix[..prefix_len]) || has_heif_extension(path) => {
                DetectedFormat::PlatformHeif(heif_media_type(path))
            }
            None => {
                let format = path
                    .extension()
                    .and_then(ImageFormat::from_extension)
                    .ok_or(CodecError::UnsupportedFormat)?;
                if format == ImageFormat::Avif {
                    DetectedFormat::Avif
                } else {
                    ensure_supported(format)?;
                    reader.set_format(format);
                    DetectedFormat::BuiltIn(format)
                }
            }
        }
    };
    Ok((reader, format))
}

fn inspect_dimensions(
    reader: SourceReader,
    format: DetectedFormat,
) -> Result<(u32, u32, Orientation), CodecError> {
    if format == DetectedFormat::Avif {
        let mut reader = reader.into_inner();
        reader.seek(SeekFrom::Start(0))?;
        let (width, height) = inspect_avif_dimensions(&mut reader)?;
        return Ok((width, height, Orientation::NoTransforms));
    }

    if let DetectedFormat::Raw(raw_format) = format {
        let bytes = read_raw_source_bytes(reader)?;
        let metadata = atlas_raw_preview_codec::inspect_raw_preview(&bytes, raw_format, MAX_SOURCE_PIXELS)?;
        let orientation =
            Orientation::from_exif(metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        return Ok((metadata.width, metadata.height, orientation));
    }

    if matches!(format, DetectedFormat::Jpeg2000(_)) {
        let bytes = read_jpeg2000_source_bytes(reader)?;
        let metadata = atlas_jpeg2000_codec::inspect_jpeg2000(&bytes, MAX_SOURCE_PIXELS)?;
        return Ok((metadata.width, metadata.height, Orientation::NoTransforms));
    }

    if format == DetectedFormat::Psd {
        let bytes = read_psd_source_bytes(reader)?;
        let metadata = atlas_psd_codec::inspect_psd(&bytes, MAX_SOURCE_PIXELS)?;
        return Ok((metadata.width, metadata.height, Orientation::NoTransforms));
    }

    if matches!(format, DetectedFormat::Svg | DetectedFormat::Svgz) {
        let bytes = read_source_bytes(reader)?;
        let metadata = if format == DetectedFormat::Svgz {
            atlas_svg_codec::inspect_svgz(&bytes, MAX_SOURCE_PIXELS)?
        } else {
            atlas_svg_codec::inspect_svg(&bytes, MAX_SOURCE_PIXELS)?
        };
        return Ok((metadata.width, metadata.height, Orientation::NoTransforms));
    }

    #[cfg(target_os = "macos")]
    if matches!(format, DetectedFormat::PlatformHeif(_)) {
        let (_source, width, height, orientation) = prepare_apple_heif_source(reader)?;
        return Ok((width, height, orientation));
    }

    #[cfg(any(windows, target_os = "linux"))]
    if matches!(format, DetectedFormat::PlatformHeif(_)) {
        let bytes = read_source_bytes(reader)?;
        let metadata = atlas_platform_image_codec::inspect_heif(&bytes, MAX_SOURCE_PIXELS)?;
        let orientation =
            Orientation::from_exif(metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        return Ok((metadata.width, metadata.height, orientation));
    }

    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((width, height, orientation))
}

fn decode_image(
    reader: SourceReader,
    format: DetectedFormat,
    max_edge: u16,
) -> Result<(DynamicImage, u32, u32, Orientation), CodecError> {
    if format == DetectedFormat::Avif {
        let mut reader = reader.into_inner();
        reader.seek(SeekFrom::Start(0))?;
        let (preflight_width, preflight_height) = inspect_avif_dimensions(&mut reader)?;
        ensure_source_pixels(preflight_width, preflight_height)?;
        reader.seek(SeekFrom::Start(0))?;
        let image = decode_avif(&mut reader)?;
        let (width, height) = (image.width(), image.height());
        ensure_source_pixels(width, height)?;
        return Ok((image, width, height, Orientation::NoTransforms));
    }

    if let DetectedFormat::Raw(raw_format) = format {
        let bytes = read_raw_source_bytes(reader)?;
        let decoded =
            atlas_raw_preview_codec::decode_raw_preview(&bytes, raw_format, max_edge, MAX_SOURCE_PIXELS)?;
        let orientation =
            Orientation::from_exif(decoded.metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(decoded.width, decoded.height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((
            DynamicImage::ImageRgba8(buffer),
            decoded.metadata.width,
            decoded.metadata.height,
            orientation,
        ));
    }

    if matches!(format, DetectedFormat::Jpeg2000(_)) {
        let bytes = read_jpeg2000_source_bytes(reader)?;
        let decoded = atlas_jpeg2000_codec::decode_jpeg2000_preview(&bytes, max_edge, MAX_SOURCE_PIXELS)?;
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(decoded.width, decoded.height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((
            DynamicImage::ImageRgba8(buffer),
            decoded.metadata.width,
            decoded.metadata.height,
            Orientation::NoTransforms,
        ));
    }

    if format == DetectedFormat::Psd {
        let bytes = read_psd_source_bytes(reader)?;
        let decoded = atlas_psd_codec::decode_psd_preview(&bytes, max_edge, MAX_SOURCE_PIXELS)?;
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(decoded.width, decoded.height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((
            DynamicImage::ImageRgba8(buffer),
            decoded.metadata.width,
            decoded.metadata.height,
            Orientation::NoTransforms,
        ));
    }

    if matches!(format, DetectedFormat::Svg | DetectedFormat::Svgz) {
        let bytes = read_source_bytes(reader)?;
        let decoded = if format == DetectedFormat::Svgz {
            atlas_svg_codec::render_svgz_preview(&bytes, max_edge, MAX_SOURCE_PIXELS)?
        } else {
            atlas_svg_codec::render_svg_preview(&bytes, max_edge, MAX_SOURCE_PIXELS)?
        };
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(decoded.width, decoded.height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((
            DynamicImage::ImageRgba8(buffer),
            decoded.metadata.width,
            decoded.metadata.height,
            Orientation::NoTransforms,
        ));
    }

    #[cfg(target_os = "macos")]
    if matches!(format, DetectedFormat::PlatformHeif(_)) {
        let (source, preflight_width, preflight_height, orientation) = prepare_apple_heif_source(reader)?;
        ensure_source_pixels(preflight_width, preflight_height)?;
        let decoded = source.decode_image_at_index(0)?;
        let width = u32::try_from(decoded.width).map_err(|_| CodecError::DimensionOverflow)?;
        let height = u32::try_from(decoded.height).map_err(|_| CodecError::DimensionOverflow)?;
        ensure_source_pixels(width, height)?;
        let rgba = unpremultiplied_rgba_from_bgra(decoded.bgra);
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((DynamicImage::ImageRgba8(buffer), width, height, orientation));
    }

    #[cfg(any(windows, target_os = "linux"))]
    if matches!(format, DetectedFormat::PlatformHeif(_)) {
        let bytes = read_source_bytes(reader)?;
        let decoded = atlas_platform_image_codec::decode_heif(&bytes, MAX_SOURCE_PIXELS)?;
        let width = decoded.metadata.width;
        let height = decoded.metadata.height;
        let orientation =
            Orientation::from_exif(decoded.metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((DynamicImage::ImageRgba8(buffer), width, height, orientation));
    }

    let reader = if format == DetectedFormat::BuiltIn(ImageFormat::Jpeg)
        && max_edge <= crate::embedded_preview::FIRST_PAINT_MAX_EDGE
    {
        let mut buffered = reader.into_inner();
        buffered.seek(SeekFrom::Start(0))?;
        let mut prefix = Vec::new();
        buffered
            .by_ref()
            .take(crate::embedded_preview::MAX_EXIF_SCAN_BYTES)
            .read_to_end(&mut prefix)?;
        buffered.seek(SeekFrom::Start(0))?;
        if let Some(decoded) = crate::embedded_preview::decode_usable_jpeg_exif_thumbnail(&prefix) {
            return Ok(decoded);
        }
        let mut rebuilt = ImageReader::new(buffered).with_guessed_format()?;
        rebuilt.set_format(ImageFormat::Jpeg);
        rebuilt
    } else {
        reader
    };

    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure_source_pixels(width, height)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let image = DynamicImage::from_decoder(decoder)?;
    Ok((image, width, height, orientation))
}

fn extract_embedded_image(
    reader: SourceReader,
    format: DetectedFormat,
    max_edge: u16,
) -> Result<(DynamicImage, u32, u32, Orientation), CodecError> {
    if let DetectedFormat::Raw(raw_format) = format {
        let bytes = read_raw_source_bytes(reader)?;
        let decoded = atlas_raw_preview_codec::extract_raw_embedded_preview(
            &bytes,
            raw_format,
            max_edge,
            MAX_SOURCE_PIXELS,
        )?;
        let orientation =
            Orientation::from_exif(decoded.metadata.orientation_exif).unwrap_or(Orientation::NoTransforms);
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(decoded.width, decoded.height, decoded.rgba)
            .ok_or(CodecError::InvalidDecodedBuffer)?;
        return Ok((
            DynamicImage::ImageRgba8(buffer),
            decoded.metadata.width,
            decoded.metadata.height,
            orientation,
        ));
    }

    if format != DetectedFormat::BuiltIn(ImageFormat::Jpeg) {
        return Err(CodecError::EmbeddedPreviewMissing);
    }

    let mut buffered = reader.into_inner();
    buffered.seek(SeekFrom::Start(0))?;
    let mut prefix = Vec::new();
    buffered
        .by_ref()
        .take(crate::embedded_preview::MAX_EXIF_SCAN_BYTES)
        .read_to_end(&mut prefix)?;
    match crate::embedded_preview::load_jpeg_exif_thumbnail(&prefix) {
        crate::embedded_preview::JpegExifThumbnail::Ready {
            image,
            source_width,
            source_height,
            orientation,
        } => Ok((image, source_width, source_height, orientation)),
        crate::embedded_preview::JpegExifThumbnail::DecodeFailed => Err(CodecError::InvalidDecodedBuffer),
        crate::embedded_preview::JpegExifThumbnail::Missing
        | crate::embedded_preview::JpegExifThumbnail::TooSmall => Err(CodecError::EmbeddedPreviewMissing),
    }
}

fn decode_avif(reader: &mut impl Read) -> Result<DynamicImage, CodecError> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let decoded = atlas_avif_codec::decode_avif(&bytes, MAX_SOURCE_PIXELS)?;
    let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(
        decoded.metadata.width,
        decoded.metadata.height,
        decoded.rgba,
    )
    .ok_or(CodecError::InvalidDecodedBuffer)?;
    Ok(DynamicImage::ImageRgba8(buffer))
}

fn inspect_avif_dimensions(reader: &mut (impl Read + Seek)) -> Result<(u32, u32), CodecError> {
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let metadata = atlas_avif_codec::inspect_avif(&bytes, MAX_SOURCE_PIXELS)?;
    Ok((metadata.width, metadata.height))
}

fn is_jpeg_xl_signature(prefix: &[u8]) -> bool {
    const CODESTREAM: &[u8] = &[0xff, 0x0a];
    const CONTAINER: &[u8] = &[
        0x00, 0x00, 0x00, 0x0c, 0x4a, 0x58, 0x4c, 0x20, 0x0d, 0x0a, 0x87, 0x0a,
    ];
    prefix.starts_with(CODESTREAM) || prefix.starts_with(CONTAINER)
}

fn is_jpeg2000_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "j2c" | "j2k" | "jp2" | "jpc" | "jpf" | "jpg2"
            )
        })
}

fn jpeg2000_media_type(prefix: &[u8]) -> Option<&'static str> {
    if prefix.starts_with(b"\0\0\0\x0cjP  ") {
        Some("image/jp2")
    } else if prefix.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        Some("image/j2c")
    } else {
        None
    }
}

fn has_extension(path: &std::path::Path, expected: &str) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

fn detect_svg_format(path: &std::path::Path, prefix: &[u8]) -> Option<DetectedFormat> {
    if has_extension(path, "svgz") || (has_extension(path, "svg") && atlas_svg_codec::looks_like_svgz(prefix))
    {
        return Some(DetectedFormat::Svgz);
    }
    if has_extension(path, "svg") || atlas_svg_codec::looks_like_svg(prefix) {
        return Some(DetectedFormat::Svg);
    }
    None
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn has_heif_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "heic" | "heics" | "heif" | "hif"
            )
        })
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn heif_media_type(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("heics") => "image/heic-sequence",
        Some("heif" | "hif") => "image/heif",
        _ => "image/heic",
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn is_heif_signature(prefix: &[u8]) -> bool {
    if prefix.len() < 12 || &prefix[4..8] != b"ftyp" {
        return false;
    }
    let major_brand = &prefix[8..12];
    is_hevc_heif_brand(major_brand)
        || prefix
            .get(16..)
            .unwrap_or_default()
            .chunks_exact(4)
            .any(is_hevc_heif_brand)
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn is_hevc_heif_brand(brand: &[u8]) -> bool {
    matches!(
        brand,
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs"
    )
}

fn read_source_bytes(reader: SourceReader) -> Result<Vec<u8>, CodecError> {
    let mut reader = reader.into_inner();
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read_raw_source_bytes(reader: SourceReader) -> Result<Vec<u8>, CodecError> {
    let mut reader = reader.into_inner();
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_RAW_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_RAW_SOURCE_BYTES {
        return Err(atlas_raw_preview_codec::RawPreviewError::SourceTooLarge.into());
    }
    Ok(bytes)
}

fn read_jpeg2000_source_bytes(reader: SourceReader) -> Result<Vec<u8>, CodecError> {
    let mut reader = reader.into_inner();
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_JPEG2000_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_JPEG2000_SOURCE_BYTES {
        return Err(atlas_jpeg2000_codec::Jpeg2000CodecError::SourceTooLarge.into());
    }
    Ok(bytes)
}

fn read_psd_source_bytes(reader: SourceReader) -> Result<Vec<u8>, CodecError> {
    let mut reader = reader.into_inner();
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_PSD_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PSD_SOURCE_BYTES {
        return Err(atlas_psd_codec::PsdCodecError::SourceTooLarge.into());
    }
    Ok(bytes)
}

#[cfg(target_os = "macos")]
fn prepare_apple_heif_source(
    reader: SourceReader,
) -> Result<(imageio::ImageSource, u32, u32, Orientation), CodecError> {
    let mut reader = reader.into_inner();
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let source = imageio::ImageSource::from_bytes(&bytes)?;
    if source.frame_count() == 0 {
        return Err(imageio::ImageError::NoImagesInSource.into());
    }
    let properties = source.properties_at_index(0)?;
    let width = apple_dimension(&properties, "PixelWidth")?;
    let height = apple_dimension(&properties, "PixelHeight")?;
    let orientation = properties
        .i64("Orientation")?
        .and_then(|value| u8::try_from(value).ok())
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);
    Ok((source, width, height, orientation))
}

#[cfg(target_os = "macos")]
fn apple_dimension(properties: &imageio::ImageProperties, key: &str) -> Result<u32, CodecError> {
    let value = properties.i64(key)?.ok_or(CodecError::InvalidDecodedBuffer)?;
    u32::try_from(value)
        .ok()
        .filter(|dimension| *dimension > 0)
        .ok_or(CodecError::DimensionOverflow)
}

#[cfg(target_os = "macos")]
fn unpremultiplied_rgba_from_bgra(mut bgra: Vec<u8>) -> Vec<u8> {
    for pixel in bgra.chunks_exact_mut(4) {
        let alpha = pixel[3];
        let red = unpremultiply_channel(pixel[2], alpha);
        let green = unpremultiply_channel(pixel[1], alpha);
        let blue = unpremultiply_channel(pixel[0], alpha);
        pixel.copy_from_slice(&[red, green, blue, alpha]);
    }
    bgra
}

#[cfg(target_os = "macos")]
fn unpremultiply_channel(value: u8, alpha: u8) -> u8 {
    match alpha {
        0 => 0,
        u8::MAX => value,
        _ => {
            let unpremultiplied =
                (u16::from(value) * u16::from(u8::MAX) + u16::from(alpha) / 2) / u16::from(alpha);
            u8::try_from(unpremultiplied.min(u16::from(u8::MAX))).unwrap_or(u8::MAX)
        }
    }
}

fn open_validated_source(
    source: &MediaSource,
) -> Result<(fs::File, fs::Metadata, SourceFingerprint), CodecError> {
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
    let fingerprint = source_fingerprint(&file, &metadata)?;
    if let Some(expected) = source.expected_file_id() {
        let expected = expected
            .to_key()
            .map_err(|_| CodecError::SourceIdentityUnavailable)?;
        match fingerprint.file_id.as_ref() {
            Some(actual) if *actual == expected => {}
            Some(_) => return Err(CodecError::SourceIdentityChanged),
            None => return Err(CodecError::SourceIdentityUnavailable),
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
    Ok((file, metadata, fingerprint))
}

fn source_fingerprint(file: &fs::File, metadata: &fs::Metadata) -> Result<SourceFingerprint, CodecError> {
    let file_id = match probe_file(file).map_err(|_| CodecError::SourceIdentityUnavailable)? {
        NativeFileIdProbe::Supported(file_id) => Some(file_id),
        NativeFileIdProbe::Unsupported(_) => None,
    };
    Ok(SourceFingerprint {
        file_id,
        byte_size: metadata.len(),
        modified_at: metadata.modified().ok(),
    })
}

fn validate_source_unchanged(
    source: &MediaSource,
    validation_file: &fs::File,
    initial: &SourceFingerprint,
) -> Result<(), CodecError> {
    let open_metadata = validation_file.metadata()?;
    let open_fingerprint = source_fingerprint(validation_file, &open_metadata)?;
    if open_fingerprint != *initial {
        return Err(CodecError::SourceChangedDuringDecode);
    }

    let path = source
        .native_path()
        .to_path_buf()
        .map_err(|_| CodecError::SourceIdentityUnavailable)?;
    let current_file = open_source_without_following_final_link(&path)?;
    let current_metadata = current_file.metadata()?;
    if !current_metadata.file_type().is_file() {
        return Err(CodecError::SourceNotRegularFile);
    }
    let current_fingerprint = source_fingerprint(&current_file, &current_metadata)?;
    if current_fingerprint != *initial {
        return Err(CodecError::SourceChangedDuringDecode);
    }
    Ok(())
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
        ImageFormat::Bmp
        | ImageFormat::Dds
        | ImageFormat::Farbfeld
        | ImageFormat::Gif
        | ImageFormat::Hdr
        | ImageFormat::Ico
        | ImageFormat::Jpeg
        | ImageFormat::OpenExr
        | ImageFormat::Png
        | ImageFormat::Pnm
        | ImageFormat::Qoi
        | ImageFormat::Tga
        | ImageFormat::Tiff
        | ImageFormat::WebP => Ok(()),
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
    #[cfg(any(unix, windows))]
    use atlas_native_file_id::{NativeFileIdProbe, probe_path};
    use base64::Engine as _;
    use image::{ImageBuffer, ImageFormat, Rgb, Rgba, codecs::jpeg::JpegEncoder};
    use tempfile::tempdir;

    #[cfg(any(unix, windows))]
    use super::decode_preview_with_hook;
    use super::{
        CodecError, decode_preview, decode_preview_with_cancel, extract_embedded_preview, inspect_source,
    };
    use std::sync::atomic::AtomicBool;

    const JPEG_XL_FIXTURE: &[u8] = &[
        0xff, 0x0a, 0x30, 0x54, 0x10, 0x09, 0x08, 0x06, 0x01, 0x00, 0x78, 0x00, 0x4b, 0x38, 0x41, 0x3c, 0xb6,
        0x3a, 0x51, 0xfe, 0x00, 0x47, 0x1e, 0xa0, 0x85, 0xb8, 0x27, 0x1a, 0x48, 0x45, 0x84, 0x1b, 0x71, 0x4f,
        0xa8, 0x3e, 0x8e, 0x30, 0x03, 0x92, 0x84, 0x01,
    ];

    // 64x64 lossless reference image from the permissively licensed OxideAV AVIF corpus.
    const AVIF_FIXTURE: &[u8] = &[
        0x00, 0x00, 0x00, 0x20, 0x66, 0x74, 0x79, 0x70, 0x61, 0x76, 0x69, 0x66, 0x00, 0x00, 0x00, 0x00, 0x61,
        0x76, 0x69, 0x66, 0x6d, 0x69, 0x66, 0x31, 0x6d, 0x69, 0x61, 0x66, 0x4d, 0x41, 0x31, 0x41, 0x00, 0x00,
        0x00, 0xeb, 0x6d, 0x65, 0x74, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0x68, 0x64, 0x6c,
        0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x70, 0x69, 0x63, 0x74, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0e, 0x70, 0x69, 0x74, 0x6d,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1e, 0x69, 0x6c, 0x6f, 0x63, 0x00, 0x00, 0x00,
        0x00, 0x44, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x13, 0x00, 0x00,
        0x00, 0x24, 0x00, 0x00, 0x00, 0x28, 0x69, 0x69, 0x6e, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x1a, 0x69, 0x6e, 0x66, 0x65, 0x02, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x61, 0x76,
        0x30, 0x31, 0x43, 0x6f, 0x6c, 0x6f, 0x72, 0x00, 0x00, 0x00, 0x00, 0x6a, 0x69, 0x70, 0x72, 0x70, 0x00,
        0x00, 0x00, 0x4b, 0x69, 0x70, 0x63, 0x6f, 0x00, 0x00, 0x00, 0x14, 0x69, 0x73, 0x70, 0x65, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x10, 0x70, 0x69, 0x78,
        0x69, 0x00, 0x00, 0x00, 0x00, 0x03, 0x08, 0x08, 0x08, 0x00, 0x00, 0x00, 0x0c, 0x61, 0x76, 0x31, 0x43,
        0x81, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x13, 0x63, 0x6f, 0x6c, 0x72, 0x6e, 0x63, 0x6c, 0x78, 0x00,
        0x01, 0x00, 0x02, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x17, 0x69, 0x70, 0x6d, 0x61, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x04, 0x01, 0x02, 0x83, 0x04, 0x00, 0x00, 0x00, 0x2c, 0x6d,
        0x64, 0x61, 0x74, 0x12, 0x00, 0x0a, 0x06, 0x38, 0x15, 0x7f, 0xfd, 0x82, 0x40, 0x32, 0x18, 0x10, 0x00,
        0x00, 0xb4, 0x51, 0xb4, 0xf0, 0xc4, 0xf3, 0x81, 0x19, 0x01, 0xe6, 0xef, 0x6a, 0x5f, 0x44, 0xd0, 0x79,
        0x17, 0xc5, 0xfe, 0x06, 0x54,
    ];

    const AVIF_ALPHA_IROT_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/libavif-alpha-irot.avif.b64");
    const DDS_DXT1_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/dds-dxt1-red-4x4.dds.b64");
    const DNG_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/dng-embedded-preview-32x32.dng.b64");
    const JP2_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossless-rgba-32x32.jp2.b64");
    const J2K_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossy-rgb-512x384.j2k.b64");
    const PSD_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/upstream-psd-0.3.5-rle-alpha.psd.b64");
    const SVGZ_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/svgz-red-40x20.svgz.b64");

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    const HEIC_FIXTURE_BASE64: &str = include_str!("../../../tests/fixtures/macos-imageio-tiny.heic.b64");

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

    fn encode_solid_jpeg(width: u32, height: u32, color: Rgb<u8>) -> Result<Vec<u8>, image::ImageError> {
        let image = ImageBuffer::from_pixel(width, height, color);
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 95).encode_image(&image)?;
        Ok(bytes)
    }

    fn synthetic_dng(previews: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = b"II*\0\x08\0\0\0\0\0\0\0".to_vec();
        for preview in previews {
            bytes.extend_from_slice(preview);
        }
        bytes.extend_from_slice(b"bounded RAW trailer");
        bytes
    }

    fn mean_rgb(rgba: &[u8]) -> (u32, u32, u32) {
        let pixels = u64::try_from(rgba.len() / 4).unwrap_or(1).max(1);
        let mut red = 0_u64;
        let mut green = 0_u64;
        let mut blue = 0_u64;
        for pixel in rgba.chunks_exact(4) {
            red += u64::from(pixel[0]);
            green += u64::from(pixel[1]);
            blue += u64::from(pixel[2]);
        }
        (
            u32::try_from(red / pixels).unwrap_or(0),
            u32::try_from(green / pixels).unwrap_or(0),
            u32::try_from(blue / pixels).unwrap_or(0),
        )
    }

    #[test]
    fn first_paint_jpeg_uses_a_usable_exif_thumbnail_and_keeps_main_source_size()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("exif-thumb.jpg");
        let main = encode_solid_jpeg(800, 600, Rgb([0, 0, 255]))?;
        let thumb = encode_solid_jpeg(320, 240, Rgb([255, 0, 0]))?;
        std::fs::write(
            &path,
            crate::embedded_preview::wrap_jpeg_with_exif_thumbnail(&main, &thumb)?,
        )?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!((metadata.source_width, metadata.source_height), (800, 600));

        let first_paint = decode_preview(&source, 160)?;
        assert_eq!(
            (
                first_paint.metadata.source_width,
                first_paint.metadata.source_height
            ),
            (800, 600)
        );
        assert_eq!(
            (first_paint.descriptor.width, first_paint.descriptor.height),
            (160, 120)
        );
        let (red, green, blue) = mean_rgb(&first_paint.rgba);
        assert!(
            red > 180 && green < 80 && blue < 80,
            "first paint should be the red thumb, got {red},{green},{blue}"
        );

        let screen = decode_preview(&source, 800)?;
        assert_eq!(
            (screen.metadata.source_width, screen.metadata.source_height),
            (800, 600)
        );
        let (red, green, blue) = mean_rgb(&screen.rgba);
        assert!(
            blue > 180 && red < 80 && green < 80,
            "screen LOD should decode the blue main JPEG, got {red},{green},{blue}"
        );

        let extracted = extract_embedded_preview(&source, 160)?;
        let (red, green, blue) = mean_rgb(&extracted.rgba);
        assert!(red > 180 && green < 80 && blue < 80);
        assert_eq!(
            (extracted.metadata.source_width, extracted.metadata.source_height),
            (800, 600)
        );
        Ok(())
    }

    #[test]
    fn tiny_exif_thumbnail_leaves_the_first_paint_decode_path_unchanged()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("tiny-thumb.jpg");
        let main = encode_solid_jpeg(400, 300, Rgb([0, 0, 255]))?;
        let thumb = encode_solid_jpeg(80, 60, Rgb([255, 0, 0]))?;
        std::fs::write(
            &path,
            crate::embedded_preview::wrap_jpeg_with_exif_thumbnail(&main, &thumb)?,
        )?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let first_paint = decode_preview(&source, 160)?;
        assert_eq!(
            (
                first_paint.metadata.source_width,
                first_paint.metadata.source_height
            ),
            (400, 300)
        );
        let (red, green, blue) = mean_rgb(&first_paint.rgba);
        assert!(
            blue > 180 && red < 80 && green < 80,
            "tiny thumb must be ignored, got {red},{green},{blue}"
        );
        assert!(matches!(
            extract_embedded_preview(&source, 160),
            Err(CodecError::EmbeddedPreviewMissing)
        ));
        Ok(())
    }

    #[test]
    fn jpeg_without_exif_still_decodes_the_main_image_at_160() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("plain.jpg");
        std::fs::write(&path, encode_solid_jpeg(120, 80, Rgb([0, 255, 0]))?)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;
        let preview = decode_preview(&source, 160)?;
        assert_eq!(
            (preview.metadata.source_width, preview.metadata.source_height),
            (120, 80)
        );
        let (red, green, blue) = mean_rgb(&preview.rgba);
        assert!(green > 180 && red < 80 && blue < 80);
        assert!(matches!(
            extract_embedded_preview(&source, 160),
            Err(CodecError::EmbeddedPreviewMissing)
        ));
        Ok(())
    }

    #[test]
    fn first_paint_raw_keeps_largest_metadata_and_extract_rejects_tiny_previews()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let usable_path = directory.path().join("camera.dng");
        std::fs::write(
            &usable_path,
            synthetic_dng(&[
                encode_solid_jpeg(80, 60, Rgb([255, 0, 0]))?,
                encode_solid_jpeg(320, 200, Rgb([0, 0, 255]))?,
                encode_solid_jpeg(800, 400, Rgb([0, 255, 0]))?,
            ]),
        )?;
        let source = MediaSource::from_absolute_path(&usable_path, None, None, None)?;
        let metadata = inspect_source(&source)?;
        assert_eq!((metadata.source_width, metadata.source_height), (800, 400));
        let first_paint = decode_preview(&source, 160)?;
        assert_eq!(
            (
                first_paint.metadata.source_width,
                first_paint.metadata.source_height
            ),
            (800, 400)
        );
        let (red, green, blue) = mean_rgb(&first_paint.rgba);
        assert!(
            blue > 180 && red < 80 && green < 80,
            "first paint should use the 320 JPEG, got {red},{green},{blue}"
        );
        let extracted = extract_embedded_preview(&source, 160)?;
        let (red, green, blue) = mean_rgb(&extracted.rgba);
        assert!(blue > 180 && red < 80 && green < 80);

        let tiny_path = directory.path().join("tiny.dng");
        let encoded = base64::engine::general_purpose::STANDARD.decode(DNG_FIXTURE_BASE64.trim())?;
        std::fs::write(&tiny_path, encoded)?;
        let tiny = MediaSource::from_absolute_path(&tiny_path, None, None, None)?;
        let tiny_preview = decode_preview(&tiny, 16)?;
        assert_eq!(
            (
                tiny_preview.metadata.source_width,
                tiny_preview.metadata.source_height
            ),
            (32, 32)
        );
        assert!(matches!(
            extract_embedded_preview(&tiny, 16),
            Err(CodecError::Raw(
                atlas_raw_preview_codec::RawPreviewError::EmbeddedPreviewMissing
            ))
        ));
        Ok(())
    }

    #[test]
    fn decodes_common_raster_formats_through_the_worker() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let image = ImageBuffer::from_pixel(12, 7, Rgba([10_u8, 20, 30, 255]));
        for (extension, format, expected_media_type) in [
            ("bmp", ImageFormat::Bmp, "image/bmp"),
            ("gif", ImageFormat::Gif, "image/gif"),
            ("ico", ImageFormat::Ico, "image/x-icon"),
            ("qoi", ImageFormat::Qoi, "image/x-qoi"),
            ("tga", ImageFormat::Tga, "image/x-targa"),
            ("tiff", ImageFormat::Tiff, "image/tiff"),
            ("webp", ImageFormat::WebP, "image/webp"),
        ] {
            let path = directory.path().join(format!("sample.{extension}"));
            image.save_with_format(&path, format)?;
            let source = MediaSource::from_absolute_path(&path, None, None, None)?;
            let metadata = inspect_source(&source)?;
            let preview = decode_preview(&source, 32)?;
            assert_eq!(metadata.media_type, expected_media_type);
            assert_eq!((metadata.source_width, metadata.source_height), (12, 7));
            assert!(preview.descriptor.width <= 32 && preview.descriptor.height <= 32);
            assert_eq!(
                preview.rgba.len(),
                preview.descriptor.width as usize * preview.descriptor.height as usize * 4
            );
        }
        Ok(())
    }

    #[test]
    fn decodes_jpeg_xl_and_avif_without_system_codecs() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        for (file_name, bytes, expected_media_type) in [
            ("tiny.jxl", JPEG_XL_FIXTURE, "image/jxl"),
            ("red.avif", AVIF_FIXTURE, "image/avif"),
        ] {
            let path = directory.path().join(file_name);
            std::fs::write(&path, bytes)?;
            let source = MediaSource::from_absolute_path(&path, None, None, None)?;
            let metadata = inspect_source(&source)?;
            let preview = decode_preview(&source, 64)?;
            assert_eq!(metadata.media_type, expected_media_type);
            assert!(metadata.source_width > 0 && metadata.source_height > 0);
            assert!(preview.descriptor.width > 0 && preview.descriptor.height > 0);
            assert_eq!(
                preview.rgba.len(),
                preview.descriptor.width as usize * preview.descriptor.height as usize * 4
            );
            if file_name == "red.avif" {
                assert_eq!((metadata.source_width, metadata.source_height), (64, 64));
                assert_eq!((preview.descriptor.width, preview.descriptor.height), (64, 64));
                assert!(
                    preview
                        .rgba
                        .chunks_exact(4)
                        .all(|pixel| { pixel[0] > pixel[1] && pixel[0] > pixel[2] && pixel[3] == u8::MAX })
                );
            }
        }
        Ok(())
    }

    #[test]
    fn decodes_avif_alpha_with_transformed_catalogue_dimensions() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("alpha-rotated.avif");
        let encoded =
            base64::engine::general_purpose::STANDARD.decode(AVIF_ALPHA_IROT_FIXTURE_BASE64.trim())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/avif");
        assert_eq!((metadata.source_width, metadata.source_height), (256, 512));
        let preview = decode_preview(&source, 640)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (320, 640));
        assert!(preview.rgba.chunks_exact(4).any(|pixel| pixel[3] < u8::MAX));
        assert!(preview.rgba.chunks_exact(4).any(|pixel| pixel[3] == u8::MAX));
        Ok(())
    }

    #[test]
    fn inspects_and_decodes_svg_at_the_requested_preview_edge() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("vector.svg");
        std::fs::write(
            &path,
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400">
                <rect width="800" height="400" fill="#22aa66"/>
            </svg>"##,
        )?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/svg+xml");
        assert_eq!((metadata.source_width, metadata.source_height), (800, 400));
        assert_eq!((metadata.display_width, metadata.display_height), (800, 400));

        let preview = decode_preview(&source, 100)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (100, 50));
        assert_eq!(
            (preview.metadata.display_width, preview.metadata.display_height),
            (800, 400)
        );
        assert_eq!(preview.rgba.len(), 100 * 50 * 4);

        let sharp = decode_preview(&source, 1_600)?;
        assert_eq!((sharp.descriptor.width, sharp.descriptor.height), (1_600, 800));
        Ok(())
    }

    #[test]
    fn detects_svg_from_xml_content_when_the_extension_is_wrong() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("icon.png");
        std::fs::write(
            &path,
            br##"<?xml version="1.0" encoding="UTF-8"?>
            <svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
                <rect width="40" height="20" fill="#ff0000"/>
            </svg>"##,
        )?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;
        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/svg+xml");
        let preview = decode_preview(&source, 80)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (80, 40));
        Ok(())
    }

    #[test]
    fn inspects_and_decodes_svgz_and_dxt1_dds() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        for (file_name, fixture, media_type, source_size, preview_size) in [
            (
                "compressed.svgz",
                SVGZ_FIXTURE_BASE64,
                "image/svg+xml",
                (40, 20),
                (10, 5),
            ),
            (
                "texture.dds",
                DDS_DXT1_FIXTURE_BASE64,
                "image/vnd-ms.dds",
                (4, 4),
                (10, 10),
            ),
        ] {
            let path = directory.path().join(file_name);
            let encoded = base64::engine::general_purpose::STANDARD.decode(fixture.trim())?;
            std::fs::write(&path, encoded)?;
            let source = MediaSource::from_absolute_path(&path, None, None, None)?;
            let metadata = inspect_source(&source)?;
            assert_eq!(metadata.media_type, media_type);
            assert_eq!((metadata.source_width, metadata.source_height), source_size);
            let preview = decode_preview(&source, 10)?;
            assert_eq!(
                (preview.descriptor.width, preview.descriptor.height),
                preview_size
            );
            assert_eq!(
                preview.rgba.len(),
                preview.descriptor.width as usize * preview.descriptor.height as usize * 4
            );
            assert!(
                preview
                    .rgba
                    .chunks_exact(4)
                    .all(|pixel| pixel[0] > pixel[1] && pixel[0] > pixel[2])
            );
        }
        Ok(())
    }

    #[test]
    fn inspects_and_decodes_a_dng_embedded_preview() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("camera.dng");
        let encoded = base64::engine::general_purpose::STANDARD.decode(DNG_FIXTURE_BASE64.trim())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/x-adobe-dng");
        assert_eq!((metadata.source_width, metadata.source_height), (32, 32));
        let preview = decode_preview(&source, 16)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (16, 16));
        assert_eq!(preview.rgba.len(), 16 * 16 * 4);
        Ok(())
    }

    #[test]
    fn inspects_and_decodes_jp2_and_raw_j2k() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let jp2_path = directory.path().join("lossless.jp2");
        let j2k_path = directory.path().join("signature-wins.jp2");
        std::fs::write(
            &jp2_path,
            base64::engine::general_purpose::STANDARD
                .decode(JP2_FIXTURE_BASE64.split_whitespace().collect::<String>())?,
        )?;
        std::fs::write(
            &j2k_path,
            base64::engine::general_purpose::STANDARD
                .decode(J2K_FIXTURE_BASE64.split_whitespace().collect::<String>())?,
        )?;

        let jp2_source = MediaSource::from_absolute_path(&jp2_path, None, None, None)?;
        let jp2_metadata = inspect_source(&jp2_source)?;
        assert_eq!(jp2_metadata.media_type, "image/jp2");
        assert_eq!((jp2_metadata.source_width, jp2_metadata.source_height), (32, 32));
        let jp2_preview = decode_preview(&jp2_source, 16)?;
        assert_eq!(
            (jp2_preview.descriptor.width, jp2_preview.descriptor.height),
            (16, 16)
        );
        assert!(jp2_preview.rgba.chunks_exact(4).any(|pixel| pixel[3] < u8::MAX));

        let j2k_source = MediaSource::from_absolute_path(&j2k_path, None, None, None)?;
        let j2k_metadata = inspect_source(&j2k_source)?;
        assert_eq!(j2k_metadata.media_type, "image/j2c");
        assert_eq!(
            (j2k_metadata.source_width, j2k_metadata.source_height),
            (512, 384)
        );
        let j2k_preview = decode_preview(&j2k_source, 128)?;
        assert_eq!(
            (j2k_preview.descriptor.width, j2k_preview.descriptor.height),
            (128, 96)
        );
        assert!(j2k_preview.rgba.chunks_exact(4).all(|pixel| pixel[3] == u8::MAX));
        Ok(())
    }

    #[test]
    fn inspects_and_decodes_a_flattened_photoshop_document() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("composition.psd");
        let encoded = base64::engine::general_purpose::STANDARD
            .decode(PSD_FIXTURE_BASE64.split_whitespace().collect::<String>())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/vnd.adobe.photoshop");
        assert_eq!((metadata.source_width, metadata.source_height), (16, 16));
        let preview = decode_preview(&source, 16)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (16, 16));
        for (index, pixel) in preview.rgba.chunks_exact(4).enumerate() {
            let x = index % 16;
            let y = index / 16;
            if (1..=9).contains(&x) && (1..=9).contains(&y) {
                assert_eq!(pixel, [255, 0, 0, 255]);
            } else {
                assert_eq!(pixel[3], 0);
            }
        }
        Ok(())
    }

    #[test]
    fn malformed_dng_is_rejected_without_aborting_the_worker() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("malformed.dng");
        std::fs::write(&path, b"II*\0\x08\0\0\0")?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        assert!(matches!(
            inspect_source(&source),
            Err(CodecError::Raw(
                atlas_raw_preview_codec::RawPreviewError::EmbeddedPreviewMissing
            ))
        ));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn decodes_heic_through_macos_imageio_with_worker_guardrails() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/heic");
        assert_eq!((metadata.source_width, metadata.source_height), (512, 384));
        let preview = decode_preview(&source, 8)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (8, 6));
        assert_eq!(preview.rgba.len(), 8 * 6 * 4);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn decodes_heic_through_libheif_with_worker_guardrails() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/heic");
        assert_eq!((metadata.source_width, metadata.source_height), (512, 384));
        let preview = decode_preview(&source, 8)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (8, 6));
        assert_eq!(preview.rgba.len(), 8 * 6 * 4);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn decodes_heic_through_windows_wic_with_worker_guardrails() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("iphone.heic");
        let encoded = base64::engine::general_purpose::STANDARD.decode(HEIC_FIXTURE_BASE64.trim())?;
        std::fs::write(&path, encoded)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        let metadata = inspect_source(&source)?;
        assert_eq!(metadata.media_type, "image/heic");
        assert_eq!((metadata.source_width, metadata.source_height), (512, 384));
        let preview = decode_preview(&source, 8)?;
        assert_eq!((preview.descriptor.width, preview.descriptor.height), (8, 6));
        assert_eq!(preview.rgba.len(), 8 * 6 * 4);
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn malformed_heic_is_rejected_without_aborting_the_worker() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("malformed.heic");
        std::fs::write(&path, b"\0\0\0\x18ftypheic\0\0\0\0heic")?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;
        #[cfg(target_os = "macos")]
        assert!(matches!(
            inspect_source(&source),
            Err(CodecError::AppleImageIo(_))
        ));
        #[cfg(target_os = "linux")]
        assert!(matches!(
            inspect_source(&source),
            Err(CodecError::PlatformHeif(_))
        ));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unpremultiplies_and_reorders_imageio_bgra_pixels() {
        assert_eq!(
            super::unpremultiplied_rgba_from_bgra(vec![25, 50, 100, 128, 4, 3, 2, 0]),
            [199, 100, 50, 128, 0, 0, 0, 0]
        );
    }

    #[test]
    fn malformed_avif_is_rejected_without_aborting_the_worker() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let path = directory.path().join("malformed.avif");
        let mut malformed = AVIF_FIXTURE.to_vec();
        malformed.remove(79);
        std::fs::write(&path, malformed)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;

        assert!(matches!(inspect_source(&source), Err(CodecError::Avif(_))));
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

    #[cfg(any(unix, windows))]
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

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_a_file_replaced_after_decode_before_publication() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        let replacement = directory.path().join("replacement.png");
        ImageBuffer::from_pixel(64, 64, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        ImageBuffer::from_pixel(64, 64, Rgba([3_u8, 2, 1, 255]))
            .save_with_format(&replacement, ImageFormat::Png)?;
        let NativeFileIdProbe::Supported(identity) = probe_path(&selected)? else {
            return Ok(());
        };
        let source = MediaSource::from_absolute_path(&selected, Some(&identity), None, None)?;
        let retired = directory.path().join("retired.png");
        let mut replacement_result = Ok(());

        let decoded = decode_preview_with_hook(&source, 32, || {
            replacement_result =
                std::fs::rename(&selected, &retired).and_then(|()| std::fs::rename(&replacement, &selected));
        });

        replacement_result?;
        assert!(matches!(decoded, Err(CodecError::SourceChangedDuringDecode)));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_an_in_place_write_after_decode_before_publication() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        ImageBuffer::from_pixel(64, 64, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        let NativeFileIdProbe::Supported(identity) = probe_path(&selected)? else {
            return Ok(());
        };
        let source = MediaSource::from_absolute_path(&selected, Some(&identity), None, None)?;
        let mut rewrite_result = Ok(());

        let decoded = decode_preview_with_hook(&source, 32, || {
            rewrite_result = ImageBuffer::from_pixel(96, 64, Rgba([4_u8, 5, 6, 255]))
                .save_with_format(&selected, ImageFormat::Png);
        });

        rewrite_result?;
        assert!(matches!(decoded, Err(CodecError::SourceChangedDuringDecode)));
        Ok(())
    }

    #[test]
    fn cancelled_preview_stops_before_decode() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempdir()?;
        let selected = directory.path().join("selected.png");
        ImageBuffer::from_pixel(64, 64, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&selected, ImageFormat::Png)?;
        let source = MediaSource::from_absolute_path(&selected, None, None, None)?;
        let cancel = AtomicBool::new(true);
        assert!(matches!(
            decode_preview_with_cancel(&source, 32, &cancel),
            Err(CodecError::Cancelled)
        ));
        Ok(())
    }
}
