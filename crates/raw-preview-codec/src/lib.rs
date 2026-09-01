//! Bounded extraction of embedded JPEG previews from common camera RAW containers.
//!
//! This crate deliberately does not develop sensor mosaics. Browse and Focus use a camera-provided
//! preview while full RAW development remains a separate, opt-in product slice.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, codecs::jpeg::JpegDecoder, metadata::Orientation};
use thiserror::Error;

/// Maximum RAW source accepted by the embedded-preview boundary.
pub const MAX_RAW_SOURCE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum decoded size of a selected embedded preview.
pub const MAX_RAW_PREVIEW_PIXELS: u64 = 100_000_000;

const MAX_JPEG_CANDIDATES: usize = 128;
const MAX_JPEG_MARKERS: usize = 256;

/// Camera RAW families for which an embedded JPEG preview can be extracted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawFormat {
    Dng,
    CanonCr2,
    CanonCr3,
    NikonNef,
    NikonNrw,
    SonyArw,
    SonySr2,
    SonySrf,
    FujifilmRaf,
    OlympusOrf,
    PanasonicRw2,
    PentaxPef,
    SamsungSrw,
}

impl RawFormat {
    /// Resolves a supported RAW family from a case-insensitive extension without a leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "dng" => Some(Self::Dng),
            "cr2" => Some(Self::CanonCr2),
            "cr3" => Some(Self::CanonCr3),
            "nef" => Some(Self::NikonNef),
            "nrw" => Some(Self::NikonNrw),
            "arw" => Some(Self::SonyArw),
            "sr2" => Some(Self::SonySr2),
            "srf" => Some(Self::SonySrf),
            "raf" => Some(Self::FujifilmRaf),
            "orf" => Some(Self::OlympusOrf),
            "rw2" => Some(Self::PanasonicRw2),
            "pef" => Some(Self::PentaxPef),
            "srw" => Some(Self::SamsungSrw),
            _ => None,
        }
    }

    /// Stable media type used by the catalogue and worker protocol.
    #[must_use]
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Dng => "image/x-adobe-dng",
            Self::CanonCr2 => "image/x-canon-cr2",
            Self::CanonCr3 => "image/x-canon-cr3",
            Self::NikonNef => "image/x-nikon-nef",
            Self::NikonNrw => "image/x-nikon-nrw",
            Self::SonyArw => "image/x-sony-arw",
            Self::SonySr2 => "image/x-sony-sr2",
            Self::SonySrf => "image/x-sony-srf",
            Self::FujifilmRaf => "image/x-fuji-raf",
            Self::OlympusOrf => "image/x-olympus-orf",
            Self::PanasonicRw2 => "image/x-panasonic-rw2",
            Self::PentaxPef => "image/x-pentax-pef",
            Self::SamsungSrw => "image/x-samsung-srw",
        }
    }
}

/// Metadata read from the selected camera-provided preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawPreviewMetadata {
    pub width: u32,
    pub height: u32,
    pub orientation_exif: u8,
}

/// Bounded straight-alpha RGBA preview plus its source metadata.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodedRawPreview {
    pub metadata: RawPreviewMetadata,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// RAW preview inspection or decoding failure.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum RawPreviewError {
    #[error("RAW source exceeds the configured byte limit")]
    SourceTooLarge,
    #[error("RAW container does not match its claimed family")]
    InvalidContainer,
    #[error("RAW source contains no supported embedded JPEG preview")]
    EmbeddedPreviewMissing,
    #[error("RAW embedded preview exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("RAW preview edge must be greater than zero")]
    InvalidPreviewEdge,
    #[error("RAW embedded preview decoding failed")]
    PreviewDecodeFailed,
    #[error("RAW embedded preview buffer has invalid dimensions")]
    InvalidDecodedBuffer,
}

/// Inspects the largest supported embedded JPEG preview without developing sensor pixels.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, malformed, mismatched or unsupported input.
pub fn inspect_raw_preview(
    bytes: &[u8],
    format: RawFormat,
    max_pixels: u64,
) -> Result<RawPreviewMetadata, RawPreviewError> {
    validate_source(bytes, format)?;
    let candidate = find_best_jpeg(bytes, max_pixels.min(MAX_RAW_PREVIEW_PIXELS))?;
    let mut decoder = JpegDecoder::new(Cursor::new(&bytes[candidate.offset..]))
        .map_err(|_| RawPreviewError::PreviewDecodeFailed)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok(RawPreviewMetadata {
        width: candidate.width,
        height: candidate.height,
        orientation_exif: orientation.to_exif(),
    })
}

/// Decodes the largest supported embedded JPEG preview and scales it to `max_edge`.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, malformed, mismatched or unsupported input.
pub fn decode_raw_preview(
    bytes: &[u8],
    format: RawFormat,
    max_edge: u16,
    max_pixels: u64,
) -> Result<DecodedRawPreview, RawPreviewError> {
    if max_edge == 0 {
        return Err(RawPreviewError::InvalidPreviewEdge);
    }
    validate_source(bytes, format)?;
    let candidate = find_best_jpeg(bytes, max_pixels.min(MAX_RAW_PREVIEW_PIXELS))?;
    let mut decoder = JpegDecoder::new(Cursor::new(&bytes[candidate.offset..]))
        .map_err(|_| RawPreviewError::PreviewDecodeFailed)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let image = DynamicImage::from_decoder(decoder).map_err(|_| RawPreviewError::PreviewDecodeFailed)?;
    if image.width() != candidate.width || image.height() != candidate.height {
        return Err(RawPreviewError::InvalidDecodedBuffer);
    }
    let preview = image
        .thumbnail(u32::from(max_edge), u32::from(max_edge))
        .to_rgba8();
    let (width, height) = preview.dimensions();
    Ok(DecodedRawPreview {
        metadata: RawPreviewMetadata {
            width: candidate.width,
            height: candidate.height,
            orientation_exif: orientation.to_exif(),
        },
        width,
        height,
        rgba: preview.into_raw(),
    })
}

fn validate_source(bytes: &[u8], format: RawFormat) -> Result<(), RawPreviewError> {
    validate_source_len(bytes.len())?;
    let matches_container = match format {
        RawFormat::Dng
        | RawFormat::CanonCr2
        | RawFormat::NikonNef
        | RawFormat::NikonNrw
        | RawFormat::SonyArw
        | RawFormat::SonySr2
        | RawFormat::SonySrf
        | RawFormat::PentaxPef
        | RawFormat::SamsungSrw => is_tiff(bytes),
        RawFormat::CanonCr3 => is_iso_base_media(bytes),
        RawFormat::FujifilmRaf => bytes.starts_with(b"FUJIFILMCCD-RAW "),
        RawFormat::OlympusOrf => is_tiff(bytes) || bytes.starts_with(b"IIRO") || bytes.starts_with(b"IIRS"),
        RawFormat::PanasonicRw2 => is_tiff(bytes) || bytes.starts_with(b"IIU\0"),
    };
    if matches_container {
        Ok(())
    } else {
        Err(RawPreviewError::InvalidContainer)
    }
}

const fn validate_source_len(byte_len: usize) -> Result<(), RawPreviewError> {
    if byte_len > MAX_RAW_SOURCE_BYTES {
        Err(RawPreviewError::SourceTooLarge)
    } else {
        Ok(())
    }
}

fn is_tiff(bytes: &[u8]) -> bool {
    bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")
}

fn is_iso_base_media(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes.get(4..8) == Some(b"ftyp")
}

#[derive(Debug, Clone, Copy)]
struct JpegCandidate {
    offset: usize,
    width: u32,
    height: u32,
}

fn find_best_jpeg(bytes: &[u8], max_pixels: u64) -> Result<JpegCandidate, RawPreviewError> {
    let mut best = None;
    let mut offset = 0_usize;
    let mut candidates = 0_usize;
    let mut oversized = false;
    while candidates < MAX_JPEG_CANDIDATES {
        if bytes.len().saturating_sub(offset) < 3 {
            break;
        }
        let Some(relative) = bytes[offset..]
            .windows(3)
            .position(|window| window[0] == 0xff && window[1] == 0xd8 && window[2] == 0xff)
        else {
            break;
        };
        let candidate_offset = offset + relative;
        candidates += 1;
        if let Some((width, height)) = jpeg_dimensions(bytes, candidate_offset) {
            let pixels = u64::from(width).saturating_mul(u64::from(height));
            if pixels > max_pixels {
                oversized = true;
            } else if pixels > 0
                && best.is_none_or(|current: JpegCandidate| {
                    pixels > u64::from(current.width) * u64::from(current.height)
                })
            {
                best = Some(JpegCandidate {
                    offset: candidate_offset,
                    width,
                    height,
                });
            }
        }
        offset = candidate_offset.saturating_add(3);
    }
    best.ok_or(if oversized {
        RawPreviewError::PixelLimitExceeded
    } else {
        RawPreviewError::EmbeddedPreviewMissing
    })
}

fn jpeg_dimensions(bytes: &[u8], offset: usize) -> Option<(u32, u32)> {
    if bytes.get(offset..offset.checked_add(2)?)? != b"\xff\xd8" {
        return None;
    }
    let mut cursor = offset.checked_add(2)?;
    for _ in 0..MAX_JPEG_MARKERS {
        while bytes.get(cursor).copied()? != 0xff {
            cursor = cursor.checked_add(1)?;
        }
        while bytes.get(cursor).copied()? == 0xff {
            cursor = cursor.checked_add(1)?;
        }
        let marker = bytes.get(cursor).copied()?;
        cursor = cursor.checked_add(1)?;
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([
            *bytes.get(cursor)?,
            *bytes.get(cursor.checked_add(1)?)?,
        ]));
        if length < 2 {
            return None;
        }
        let payload = cursor.checked_add(2)?;
        let end = cursor.checked_add(length)?;
        if end > bytes.len() {
            return None;
        }
        if matches!(marker, 0xc0..=0xc2) {
            let height = u32::from(u16::from_be_bytes([
                *bytes.get(payload.checked_add(1)?)?,
                *bytes.get(payload.checked_add(2)?)?,
            ]));
            let width = u32::from(u16::from_be_bytes([
                *bytes.get(payload.checked_add(3)?)?,
                *bytes.get(payload.checked_add(4)?)?,
            ]));
            return (width > 0 && height > 0).then_some((width, height));
        }
        cursor = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb, codecs::jpeg::JpegEncoder};

    use super::{
        MAX_RAW_SOURCE_BYTES, RawFormat, RawPreviewError, decode_raw_preview, inspect_raw_preview,
        validate_source_len,
    };

    fn jpeg(width: u32, height: u32, color: Rgb<u8>) -> Result<Vec<u8>, image::ImageError> {
        let image = ImageBuffer::from_pixel(width, height, color);
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&image)?;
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

    #[test]
    fn recognizes_the_supported_raw_extension_matrix() {
        for extension in [
            "dng", "cr2", "cr3", "nef", "nrw", "arw", "sr2", "srf", "raf", "orf", "rw2", "pef", "srw",
        ] {
            assert!(RawFormat::from_extension(extension).is_some());
            assert!(RawFormat::from_extension(&extension.to_ascii_uppercase()).is_some());
        }
        assert_eq!(RawFormat::from_extension("raw"), None);
    }

    #[test]
    fn selects_and_scales_the_largest_embedded_preview() -> Result<(), Box<dyn std::error::Error>> {
        let bytes = synthetic_dng(&[jpeg(8, 8, Rgb([0, 255, 0]))?, jpeg(40, 20, Rgb([255, 0, 0]))?]);
        let metadata = inspect_raw_preview(&bytes, RawFormat::Dng, 10_000)?;
        assert_eq!((metadata.width, metadata.height), (40, 20));

        let decoded = decode_raw_preview(&bytes, RawFormat::Dng, 10, 10_000)?;
        assert_eq!((decoded.metadata.width, decoded.metadata.height), (40, 20));
        assert_eq!((decoded.width, decoded.height), (10, 5));
        assert!(
            decoded
                .rgba
                .chunks_exact(4)
                .all(|pixel| pixel[0] > 240 && pixel[1] < 16)
        );
        Ok(())
    }

    #[test]
    fn rejects_mismatched_missing_oversized_and_excessive_sources() -> Result<(), Box<dyn std::error::Error>>
    {
        assert_eq!(
            inspect_raw_preview(b"not a DNG", RawFormat::Dng, u64::MAX),
            Err(RawPreviewError::InvalidContainer)
        );
        assert_eq!(
            inspect_raw_preview(b"II*\0\x08\0\0\0", RawFormat::Dng, u64::MAX),
            Err(RawPreviewError::EmbeddedPreviewMissing)
        );
        let bytes = synthetic_dng(&[jpeg(40, 20, Rgb([1, 2, 3]))?]);
        assert_eq!(
            inspect_raw_preview(&bytes, RawFormat::Dng, 100),
            Err(RawPreviewError::PixelLimitExceeded)
        );
        assert_eq!(
            validate_source_len(MAX_RAW_SOURCE_BYTES + 1),
            Err(RawPreviewError::SourceTooLarge)
        );
        Ok(())
    }
}
