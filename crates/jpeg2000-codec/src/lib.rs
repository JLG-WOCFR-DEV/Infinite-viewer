//! Bounded JPEG 2000 metadata inspection and preview decoding.
//!
//! JP2 containers and raw Part-1 codestreams are decoded in pure Rust. The decoder receives a
//! reduced-resolution target before sample reconstruction, then the result is resized to the exact
//! preview bound and converted to straight-alpha sRGB RGBA8.

#![forbid(unsafe_code)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro_jpeg2000::{ColorSpace, DecodeSettings, DecoderContext, Image};
use image::DynamicImage;
use thiserror::Error;

/// Maximum JPEG 2000 source read into the isolated media worker.
pub const MAX_JPEG2000_SOURCE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum source image area accepted before preview decoding.
pub const MAX_JPEG2000_PIXELS: u64 = 250_000_000;
/// Maximum preview edge accepted by the codec boundary.
pub const MAX_JPEG2000_PREVIEW_EDGE: u16 = 4_096;

/// Metadata for a supported JPEG 2000 image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jpeg2000Metadata {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub has_alpha: bool,
    pub format: Jpeg2000Format,
}

/// JPEG 2000 container flavour detected from the byte signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jpeg2000Format {
    Jp2,
    Codestream,
}

impl Jpeg2000Format {
    /// Registered media type used by the catalogue and worker protocol.
    #[must_use]
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Jp2 => "image/jp2",
            Self::Codestream => "image/j2c",
        }
    }
}

/// A bounded straight-alpha sRGB RGBA8 preview plus source metadata.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodedJpeg2000Preview {
    pub metadata: Jpeg2000Metadata,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The colour a JPEG 2000 image declares in its JP2 `colr` box. A raw codestream has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Jpeg2000Colour {
    /// Enumerated sRGB, or sYCC already converted to RGB by the decoder.
    Srgb,
    /// Enumerated greyscale.
    Gray,
    /// A restricted or any ICC profile.
    Icc(Vec<u8>),
    /// No usable declaration: a raw codestream or an unknown enumeration.
    Unspecified,
}

/// Full-resolution samples at their own precision, for the v2 working-space path.
#[derive(Debug, PartialEq)]
pub struct DecodedJpeg2000Samples {
    pub metadata: Jpeg2000Metadata,
    pub width: u32,
    pub height: u32,
    /// 1 (gray), 2 (gray and alpha), 3 (RGB) or 4 (RGBA), interleaved.
    pub channels: u8,
    /// Each component divided by its maximum code value, so in [0, 1] whatever its bit depth.
    pub samples: Vec<f32>,
    pub colour: Jpeg2000Colour,
}

/// Redacted failure at the JPEG 2000 boundary.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum Jpeg2000CodecError {
    #[error("JPEG 2000 source exceeds the configured byte limit")]
    SourceTooLarge,
    #[error("JPEG 2000 container or codestream is invalid")]
    InvalidContainer,
    #[error("JPEG 2000 dimensions are missing or invalid")]
    InvalidDimensions,
    #[error("JPEG 2000 source exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("JPEG 2000 preview edge must be greater than zero")]
    InvalidPreviewEdge,
    #[error("JPEG 2000 preview edge exceeds the configured limit")]
    PreviewEdgeTooLarge,
    #[error("JPEG 2000 sample decode or colour conversion failed")]
    DecodeFailed,
    #[error("JPEG 2000 decoder aborted while processing malformed input")]
    DecoderPanicked,
    #[error("JPEG 2000 decoded buffer is inconsistent with its dimensions")]
    InvalidDecodedBuffer,
    #[error("JPEG 2000 component layout is unsupported for full-precision decoding")]
    UnsupportedComponents,
}

/// Inspects a JP2 container or raw J2K/J2C codestream without decoding its samples.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, malformed or excessive input.
pub fn inspect_jpeg2000(bytes: &[u8], max_pixels: u64) -> Result<Jpeg2000Metadata, Jpeg2000CodecError> {
    validate_source_len(bytes)?;
    let format = detect_format(bytes)?;
    let metadata = catch_unwind(AssertUnwindSafe(|| {
        let image = Image::new(bytes, &DecodeSettings::default())
            .map_err(|_| Jpeg2000CodecError::InvalidContainer)?;
        Ok(metadata_from_image(&image, format))
    }))
    .map_err(|_| Jpeg2000CodecError::DecoderPanicked)??;
    validate_dimensions(metadata.width, metadata.height, max_pixels)?;
    Ok(metadata)
}

/// Decodes a bounded JP2/J2K preview and converts it to straight-alpha sRGB RGBA8.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, malformed, unsupported or excessive input.
pub fn decode_jpeg2000_preview(
    bytes: &[u8],
    max_edge: u16,
    max_pixels: u64,
) -> Result<DecodedJpeg2000Preview, Jpeg2000CodecError> {
    if max_edge == 0 {
        return Err(Jpeg2000CodecError::InvalidPreviewEdge);
    }
    if max_edge > MAX_JPEG2000_PREVIEW_EDGE {
        return Err(Jpeg2000CodecError::PreviewEdgeTooLarge);
    }
    let metadata = inspect_jpeg2000(bytes, max_pixels)?;
    let (target_width, target_height) = fit_within_edge(metadata.width, metadata.height, u32::from(max_edge));
    let decoded = decode_samples(bytes, Some((target_width, target_height)))?;
    rgba_result(metadata, &decoded.thumbnail(target_width, target_height))
}

/// Decodes a JP2/J2K image at its full resolution and converts it to straight-alpha sRGB RGBA8.
///
/// The source byte and pixel limits match [`decode_jpeg2000_preview`]; no preview edge applies.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, malformed, unsupported or excessive input.
pub fn decode_jpeg2000_image(
    bytes: &[u8],
    max_pixels: u64,
) -> Result<DecodedJpeg2000Preview, Jpeg2000CodecError> {
    let metadata = inspect_jpeg2000(bytes, max_pixels)?;
    let decoded = decode_samples(bytes, None)?;
    if (decoded.width(), decoded.height()) != (metadata.width, metadata.height) {
        return Err(Jpeg2000CodecError::InvalidDecodedBuffer);
    }
    rgba_result(metadata, &decoded)
}

/// Decodes a JP2/J2K image at full resolution, keeping each component's precision (up to 16 bits) instead of
/// converting to RGBA8. The V1 entry points are unchanged.
///
/// # Errors
///
/// Returns the errors of [`decode_jpeg2000_image`], and [`Jpeg2000CodecError::UnsupportedComponents`] for CMYK,
/// subsampled components or a channel count other than 1 to 4.
pub fn decode_jpeg2000_samples(
    bytes: &[u8],
    max_pixels: u64,
) -> Result<DecodedJpeg2000Samples, Jpeg2000CodecError> {
    let metadata = inspect_jpeg2000(bytes, max_pixels)?;
    catch_unwind(AssertUnwindSafe(|| {
        let image =
            Image::new(bytes, &DecodeSettings::default()).map_err(|_| Jpeg2000CodecError::DecodeFailed)?;
        let colour = match image.color_space() {
            ColorSpace::Gray => Jpeg2000Colour::Gray,
            ColorSpace::RGB => Jpeg2000Colour::Srgb,
            ColorSpace::Icc { profile, .. } => Jpeg2000Colour::Icc(profile.clone()),
            ColorSpace::Unknown { .. } => Jpeg2000Colour::Unspecified,
            ColorSpace::CMYK => return Err(Jpeg2000CodecError::UnsupportedComponents),
        };
        let mut context = DecoderContext::default();
        let decoded = image
            .decode(&mut context)
            .map_err(|_| Jpeg2000CodecError::DecodeFailed)?;
        let components = decoded.components();
        let pixels = usize::try_from(u64::from(metadata.width) * u64::from(metadata.height))
            .map_err(|_| Jpeg2000CodecError::InvalidDecodedBuffer)?;
        let channels =
            u8::try_from(components.len()).map_err(|_| Jpeg2000CodecError::UnsupportedComponents)?;
        if !(1..=4).contains(&channels)
            || components.iter().any(|component| {
                component.samples().len() != pixels || !(1..=16).contains(&component.bit_depth())
            })
        {
            return Err(Jpeg2000CodecError::UnsupportedComponents);
        }
        let scales: Vec<f32> = components
            .iter()
            .map(|component| 1.0 / f32::from(u16::MAX >> (16 - component.bit_depth())))
            .collect();
        let mut samples = Vec::with_capacity(pixels * components.len());
        for index in 0..pixels {
            for (component, scale) in components.iter().zip(&scales) {
                samples.push(component.samples()[index] * scale);
            }
        }
        Ok(DecodedJpeg2000Samples {
            metadata,
            width: metadata.width,
            height: metadata.height,
            channels,
            samples,
            colour,
        })
    }))
    .map_err(|_| Jpeg2000CodecError::DecoderPanicked)?
}

fn decode_samples(
    bytes: &[u8],
    target_resolution: Option<(u32, u32)>,
) -> Result<DynamicImage, Jpeg2000CodecError> {
    let settings = DecodeSettings {
        target_resolution,
        ..DecodeSettings::default()
    };
    catch_unwind(AssertUnwindSafe(|| {
        let image = Image::new(bytes, &settings).map_err(|_| Jpeg2000CodecError::DecodeFailed)?;
        DynamicImage::from_decoder(image).map_err(|_| Jpeg2000CodecError::DecodeFailed)
    }))
    .map_err(|_| Jpeg2000CodecError::DecoderPanicked)?
}

fn rgba_result(
    metadata: Jpeg2000Metadata,
    image: &DynamicImage,
) -> Result<DecodedJpeg2000Preview, Jpeg2000CodecError> {
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    let expected_len = usize::try_from(u64::from(width) * u64::from(height) * 4)
        .map_err(|_| Jpeg2000CodecError::InvalidDecodedBuffer)?;
    let rgba = rgba.into_raw();
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return Err(Jpeg2000CodecError::InvalidDecodedBuffer);
    }
    Ok(DecodedJpeg2000Preview {
        metadata,
        width,
        height,
        rgba,
    })
}

fn metadata_from_image(image: &Image<'_>, format: Jpeg2000Format) -> Jpeg2000Metadata {
    Jpeg2000Metadata {
        width: image.width(),
        height: image.height(),
        bit_depth: image.original_bit_depth(),
        has_alpha: image.has_alpha(),
        format,
    }
}

fn detect_format(bytes: &[u8]) -> Result<Jpeg2000Format, Jpeg2000CodecError> {
    if bytes.starts_with(b"\0\0\0\x0cjP  ") {
        Ok(Jpeg2000Format::Jp2)
    } else if bytes.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        Ok(Jpeg2000Format::Codestream)
    } else {
        Err(Jpeg2000CodecError::InvalidContainer)
    }
}

const fn validate_source_len(bytes: &[u8]) -> Result<(), Jpeg2000CodecError> {
    if bytes.len() > MAX_JPEG2000_SOURCE_BYTES {
        Err(Jpeg2000CodecError::SourceTooLarge)
    } else {
        Ok(())
    }
}

fn validate_dimensions(width: u32, height: u32, max_pixels: u64) -> Result<(), Jpeg2000CodecError> {
    if width == 0 || height == 0 {
        return Err(Jpeg2000CodecError::InvalidDimensions);
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(Jpeg2000CodecError::InvalidDimensions)?;
    if pixels > max_pixels.min(MAX_JPEG2000_PIXELS) {
        return Err(Jpeg2000CodecError::PixelLimitExceeded);
    }
    Ok(())
}

fn fit_within_edge(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    if width <= max_edge && height <= max_edge {
        return (width, height);
    }
    if width >= height {
        let scaled_height = (u64::from(height) * u64::from(max_edge) / u64::from(width)).max(1);
        (max_edge, u32::try_from(scaled_height).unwrap_or(1))
    } else {
        let scaled_width = (u64::from(width) * u64::from(max_edge) / u64::from(height)).max(1);
        (u32::try_from(scaled_width).unwrap_or(1), max_edge)
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;

    use super::{
        Jpeg2000CodecError, Jpeg2000Colour, Jpeg2000Format, MAX_JPEG2000_PREVIEW_EDGE,
        MAX_JPEG2000_SOURCE_BYTES, decode_jpeg2000_image, decode_jpeg2000_preview, decode_jpeg2000_samples,
        fit_within_edge, inspect_jpeg2000,
    };

    const JP2_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossless-rgba-32x32.jp2.b64");
    const J2K_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossy-rgb-512x384.j2k.b64");
    const JP2_16_BIT_FIXTURE_BASE64: &str =
        include_str!("../../../tests/fixtures/openjpeg-lossless-rgb16-64x4.jp2.b64");
    const JP2_SOURCE_PNG: &[u8] = include_bytes!("../../../apps/desktop/src-tauri/icons/32x32.png");

    fn decode_fixture(encoded: &str) -> Result<Vec<u8>, base64::DecodeError> {
        base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())
    }

    #[test]
    fn rejects_invalid_oversized_and_excessive_inputs() {
        assert!(matches!(
            inspect_jpeg2000(b"not a codestream", u64::MAX),
            Err(Jpeg2000CodecError::InvalidContainer)
        ));
        assert!(matches!(
            inspect_jpeg2000(&vec![0; MAX_JPEG2000_SOURCE_BYTES + 1], u64::MAX),
            Err(Jpeg2000CodecError::SourceTooLarge)
        ));
        assert!(matches!(
            decode_jpeg2000_preview(b"not a codestream", 0, u64::MAX),
            Err(Jpeg2000CodecError::InvalidPreviewEdge)
        ));
        assert!(matches!(
            decode_jpeg2000_preview(b"not a codestream", MAX_JPEG2000_PREVIEW_EDGE + 1, u64::MAX),
            Err(Jpeg2000CodecError::PreviewEdgeTooLarge)
        ));
    }

    #[test]
    fn preview_geometry_never_upscales_and_preserves_extreme_aspects() {
        assert_eq!(fit_within_edge(100, 50, 640), (100, 50));
        assert_eq!(fit_within_edge(10_000, 100, 640), (640, 6));
        assert_eq!(fit_within_edge(100, 10_000, 640), (6, 640));
    }

    #[test]
    fn decodes_lossless_jp2_with_alpha_and_raw_lossy_j2k() -> Result<(), Box<dyn std::error::Error>> {
        let jp2 = decode_fixture(JP2_FIXTURE_BASE64)?;
        let metadata = inspect_jpeg2000(&jp2, 1_024)?;
        assert_eq!((metadata.width, metadata.height), (32, 32));
        assert_eq!(metadata.bit_depth, 8);
        assert!(metadata.has_alpha);
        assert_eq!(metadata.format, Jpeg2000Format::Jp2);
        assert_eq!(metadata.format.media_type(), "image/jp2");
        assert!(matches!(
            inspect_jpeg2000(&jp2, 1_023),
            Err(Jpeg2000CodecError::PixelLimitExceeded)
        ));
        let decoded = decode_jpeg2000_preview(&jp2, 32, 1_024)?;
        let source = image::load_from_memory(JP2_SOURCE_PNG)?.to_rgba8();
        assert_eq!(decoded.rgba, source.into_raw());

        let j2k = decode_fixture(J2K_FIXTURE_BASE64)?;
        let metadata = inspect_jpeg2000(&j2k, 512 * 384)?;
        assert_eq!((metadata.width, metadata.height), (512, 384));
        assert_eq!(metadata.bit_depth, 8);
        assert!(!metadata.has_alpha);
        assert_eq!(metadata.format, Jpeg2000Format::Codestream);
        assert_eq!(metadata.format.media_type(), "image/j2c");
        let decoded = decode_jpeg2000_preview(&j2k, 128, 512 * 384)?;
        assert_eq!((decoded.width, decoded.height), (128, 96));
        assert_eq!(decoded.rgba.len(), 128 * 96 * 4);
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == u8::MAX)
        );
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] != pixel[1])
        );
        Ok(())
    }

    #[test]
    fn full_resolution_decode_is_not_bounded_by_the_preview_edge() -> Result<(), Box<dyn std::error::Error>> {
        let jp2 = decode_fixture(JP2_FIXTURE_BASE64)?;
        let full = decode_jpeg2000_image(&jp2, 1_024)?;
        let source = image::load_from_memory(JP2_SOURCE_PNG)?.to_rgba8();
        assert_eq!((full.width, full.height), (32, 32));
        assert_eq!(full.rgba, source.into_raw());
        assert!(matches!(
            decode_jpeg2000_image(&jp2, 1_023),
            Err(Jpeg2000CodecError::PixelLimitExceeded)
        ));

        let j2k = decode_fixture(J2K_FIXTURE_BASE64)?;
        let full = decode_jpeg2000_image(&j2k, u64::MAX)?;
        assert_eq!((full.width, full.height), (512, 384));
        assert_eq!(full.rgba.len(), 512 * 384 * 4);
        assert_eq!(full.rgba, decode_jpeg2000_preview(&j2k, 512, u64::MAX)?.rgba);
        assert!(matches!(
            decode_jpeg2000_image(b"not a codestream", u64::MAX),
            Err(Jpeg2000CodecError::InvalidContainer)
        ));
        Ok(())
    }

    #[test]
    fn full_precision_samples_keep_sixteen_bits() -> Result<(), Box<dyn std::error::Error>> {
        let jp2 = decode_fixture(JP2_16_BIT_FIXTURE_BASE64)?;
        let decoded = decode_jpeg2000_samples(&jp2, u64::MAX)?;
        assert_eq!((decoded.width, decoded.height, decoded.channels), (64, 4, 3));
        assert_eq!(decoded.metadata.bit_depth, 16);
        assert_eq!(decoded.colour, Jpeg2000Colour::Srgb);
        // The generator's ramp, recovered exactly from the lossless codestream.
        for (index, pixel) in decoded.samples.as_chunks::<3>().0.iter().enumerate() {
            let (x, y) = (u32::try_from(index % 64)?, u32::try_from(index / 64)?);
            let expected = [20_000 + x * 5 + y * 1_000, 40_000 - x * 3, 1_000 * y + x];
            for (sample, code) in pixel.iter().zip(expected) {
                let restored = (sample * f32::from(u16::MAX)).round();
                assert!(
                    (restored - f32::from(u16::try_from(code)?)).abs() < 0.5,
                    "pixel {x},{y}"
                );
            }
        }
        // 8 bits would merge the red ramp's 5-code steps; 16 bits keep all 64 levels of the first row.
        let reds: std::collections::BTreeSet<u32> = decoded
            .samples
            .as_chunks::<3>()
            .0
            .iter()
            .take(64)
            .map(|p| p[0].to_bits())
            .collect();
        assert_eq!(reds.len(), 64);

        let alpha = decode_jpeg2000_samples(&decode_fixture(JP2_FIXTURE_BASE64)?, 1_024)?;
        assert_eq!(alpha.channels, 4);
        let source = image::load_from_memory(JP2_SOURCE_PNG)?.to_rgba8().into_raw();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the samples are in [0, 1], so the rounded code fits in u8"
        )]
        let as_bytes: Vec<u8> = alpha.samples.iter().map(|v| (v * 255.0).round() as u8).collect();
        assert_eq!(as_bytes, source, "8-bit sources round-trip exactly");
        assert_eq!(
            decode_jpeg2000_samples(b"not a codestream", u64::MAX),
            Err(Jpeg2000CodecError::InvalidContainer)
        );
        Ok(())
    }
}
