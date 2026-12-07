//! v2 decoding into the working space (phase 2, P2.2).
//!
//! [`decode_working`] turns a file's bytes into a [`DecodedImage`]: straight-alpha RGBA f16 in linear Rec.2020,
//! unclamped, with 1.0 = 203 cd/m². Samples stay at the codec's own depth until the colour conversion of
//! `color-management`; nothing goes through 8 bits. The V1 media worker keeps its own 8-bit path: this crate adds
//! the v2 path beside it and changes none of the V1 output.
//!
//! Formats covered so far: PNG (with `cICP`), `OpenEXR` (with `chromaticities`, any of R, G and B, or grey), JPEG 2000
//! (up to 16 bits per component, with its `colr` box), Photoshop's flattened composite (8 or 16 bits, with its ICC
//! profile), the largest JPEG embedded in a RAW file and SVG at its intrinsic size (both 8-bit sources, widened without
//! inventing precision), HEIC and HEIF through `ImageIO` in half float on macOS, AVIF through libdav1d with the
//! container parser of `avif-rust` (decision D10), JPEG XL through `jxl-oxide` (decision D11), TIFF at the depths the
//! `image` crate refuses (10, 12, 14 or 24 bits, unpacked here), and the other formats the `image` crate decodes (TIFF,
//! JPEG, WebP, GIF, BMP, ICO, TGA, PNM, QOI, DDS, farbfeld, Radiance HDR). `OpenEXR` luminance and chroma go through
//! `ImageIO`, on macOS only. HEIF on Windows and Linux comes with those sessions.
//!
//! A JPEG (Ultra HDR, ISO 21496-1, Apple), an AVIF (`tmap`) or an HEIC (through `ImageIO`) that carries a gain map
//! keeps it beside its base rendition, in [`DecodedImage::gain_map`]; a map that cannot be read leaves the base.

mod avif;
mod gain_map;
mod jpeg_xl;
mod openexr;
mod packed_tiff;
mod probe;
mod raster;
mod readers;
mod tiff_rows;
mod ultra_hdr;

use atlas_raw_preview_codec::RawFormat;
use color_management::ConversionError;
use decoded_image::{ContractError, DecodedImage};
use image::ImageFormat;
use thiserror::Error;

pub use probe::{Probe, probe};
pub use raster::{Converted, RowSource, Samples, Staged, orient};

/// The V1 media worker's pixel limit, kept for the v2 path.
pub const MAX_SOURCE_PIXELS: u64 = 250_000_000;

/// Bounds a decode accepts before allocating its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_pixels: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pixels: MAX_SOURCE_PIXELS,
        }
    }
}

impl Limits {
    fn check(self, width: u32, height: u32) -> Result<(), DecodeError> {
        let pixels = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 {
            return Err(DecodeError::Layout("zero dimension"));
        }
        if pixels > self.max_pixels {
            return Err(DecodeError::TooManyPixels { width, height });
        }
        Ok(())
    }
}

/// A container the v2 path decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    OpenExr,
    /// A JP2 container or a raw codestream.
    Jpeg2000,
    /// A PSD or PSB document's flattened composite.
    Psd,
    /// A camera RAW file's largest embedded JPEG preview; the family comes from the file extension.
    Raw(RawFormat),
    Svg,
    /// Gzip-compressed SVG.
    Svgz,
    /// HEVC-coded HEIF (HEIC), decoded by the platform.
    Heif,
    /// AV1-coded HEIF: the primary item and its alpha.
    Avif,
    /// A JPEG XL codestream or container: its first keyframe.
    JpegXl,
    /// Another format of the `image` crate.
    Image(ImageFormat),
}

/// Formats left to later lots; [`decode_working`] names them so a caller can fall back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deferred {
    /// HEIF outside macOS: WIC and libheif come with the Windows and Linux sessions.
    Heif,
}

/// A decode that failed. Messages never quote a path: the decoder only sees bytes.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum DecodeError {
    #[error("the format is not recognised or not supported")]
    UnsupportedFormat,
    #[error("{0:?} is not decoded by the v2 path yet")]
    Deferred(Deferred),
    #[error("{width}×{height} exceeds the pixel limit")]
    TooManyPixels { width: u32, height: u32 },
    #[error("invalid layout: {0}")]
    Layout(&'static str),
    #[error("PNG: {0}")]
    Png(String),
    #[error("OpenEXR: {0}")]
    Exr(String),
    #[error("TIFF: {0}")]
    Tiff(String),
    #[error("image: {0}")]
    Image(String),
    #[error(transparent)]
    Jpeg2000(#[from] atlas_jpeg2000_codec::Jpeg2000CodecError),
    #[error(transparent)]
    Psd(#[from] atlas_psd_codec::PsdCodecError),
    #[error(transparent)]
    Raw(#[from] atlas_raw_preview_codec::RawPreviewError),
    #[error("SVG: {0}")]
    Svg(String),
    #[error("ImageIO: {0}")]
    Platform(String),
    #[error("AVIF: {0}")]
    Avif(String),
    #[error("JPEG XL: {0}")]
    JpegXl(String),
    #[error(transparent)]
    Conversion(#[from] ConversionError),
    #[error(transparent)]
    Contract(#[from] ContractError),
    /// The caller asked the conversion to stop ([`Staged::convert_into_while`]): the file is not at fault.
    #[error("the decode was stopped")]
    Stopped,
}

/// Recognises a container from its file extension, then its leading bytes, as the V1 worker does: RAW families
/// share the TIFF signature, so only the extension tells them apart.
///
/// # Errors
///
/// Same as [`detect`].
pub fn detect_named(bytes: &[u8], extension: Option<&str>) -> Result<Format, DecodeError> {
    let extension = extension.map(str::to_ascii_lowercase);
    let named = |name: &str| extension.as_deref() == Some(name);
    if let Some(format) = extension.as_deref().and_then(RawFormat::from_extension) {
        return Ok(Format::Raw(format));
    }
    if named("svgz") || (named("svg") && atlas_svg_codec::looks_like_svgz(bytes)) {
        return Ok(Format::Svgz);
    }
    if named("svg") {
        return Ok(Format::Svg);
    }
    detect(bytes)
}

/// Recognises a container from its leading bytes alone. SVGZ (plain gzip) and RAW files need [`detect_named`].
///
/// # Errors
///
/// Returns [`DecodeError::UnsupportedFormat`] for bytes no reader recognises.
pub fn detect(bytes: &[u8]) -> Result<Format, DecodeError> {
    if bytes.starts_with(&[0xff, 0x0a]) || bytes.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n") {
        return Ok(Format::JpegXl);
    }
    if bytes.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n") || bytes.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        return Ok(Format::Jpeg2000);
    }
    if bytes.starts_with(b"8BPS") {
        return Ok(Format::Psd);
    }
    if is_hevc_heif(bytes) {
        return Ok(Format::Heif);
    }
    if atlas_svg_codec::looks_like_svg(bytes) {
        return Ok(Format::Svg);
    }
    match image::guess_format(bytes).map_err(|_| DecodeError::UnsupportedFormat)? {
        ImageFormat::Png => Ok(Format::Png),
        ImageFormat::OpenExr => Ok(Format::OpenExr),
        ImageFormat::Avif => Ok(Format::Avif),
        format @ (ImageFormat::Bmp
        | ImageFormat::Dds
        | ImageFormat::Farbfeld
        | ImageFormat::Gif
        | ImageFormat::Hdr
        | ImageFormat::Ico
        | ImageFormat::Jpeg
        | ImageFormat::Pnm
        | ImageFormat::Qoi
        | ImageFormat::Tga
        | ImageFormat::Tiff
        | ImageFormat::WebP) => Ok(Format::Image(format)),
        _ => Err(DecodeError::UnsupportedFormat),
    }
}

/// An ISO base media file whose major or compatible brands name HEVC-coded HEIF, as the V1 worker recognises it.
fn is_hevc_heif(bytes: &[u8]) -> bool {
    let hevc = |brand: &[u8]| {
        matches!(
            brand,
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs"
        )
    };
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let size = usize::try_from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .unwrap_or(0)
        .min(bytes.len());
    hevc(&bytes[8..12])
        || bytes
            .get(16..size)
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|brand| hevc(brand))
}

/// Decodes `bytes` into the working space.
///
/// # Errors
///
/// Returns a [`DecodeError`] for an unsupported or deferred format, a source over `limits`, a codec failure, or a
/// result that breaks the decoding contract.
pub fn decode_working(bytes: &[u8], limits: Limits) -> Result<DecodedImage, DecodeError> {
    decode_working_named(bytes, None, limits)
}

/// [`decode_working`] for a file whose extension is known, which RAW files need.
///
/// # Errors
///
/// Same as [`decode_working`].
pub fn decode_working_named(
    bytes: &[u8],
    extension: Option<&str>,
    limits: Limits,
) -> Result<DecodedImage, DecodeError> {
    decode_whole(bytes, extension, limits)?.finish()
}

/// Stages `bytes` for their conversion to the working space, and takes them (lot B2).
///
/// A format whose codec reads rows (a PNG that is not interlaced, a TIFF in plain strips) is not decoded yet: the
/// staged image keeps the file and decodes it band by band as [`Staged::convert_into`] converts, so the image's
/// own samples are never all held. For the other formats the codec runs now, and the file's bytes are freed before
/// this returns. Either way the conversion writes where its caller wants, turned into place band by band: the
/// decode worker points it at its shared region.
///
/// The pixels are those of [`decode_working_named`], bit for bit.
///
/// # Errors
///
/// Returns a [`DecodeError`] for an unsupported or deferred format, a source over `limits` or a codec failure.
pub fn decode_staged(bytes: Vec<u8>, extension: Option<&str>, limits: Limits) -> Result<Staged, DecodeError> {
    match detect_named(&bytes, extension)? {
        Format::Png => readers::png_staged(bytes, limits),
        Format::Image(ImageFormat::Tiff) if tiff_rows::reads_by_rows(&bytes, limits) => {
            tiff_rows::staged(bytes, limits)
        }
        _ => decode_whole(&bytes, extension, limits),
    }
}

/// Stages a fast thumbnail whose longest edge is at most `max_edge` pixels.
///
/// On macOS, uses `ImageIO`'s `CGImageSourceCreateThumbnailAtIndex` for supported formats (HEIF, JPEG, PNG,
/// TIFF, WebP, GIF, BMP, ICO, RAW) to leverage embedded EXIF thumbnails and hardware subsampling without
/// decoding the full image. Falls back to full decode + linear-light box downscaling for other formats.
///
/// # Errors
///
/// Same as [`decode_staged`].
pub fn decode_thumbnail_staged(
    bytes: &[u8],
    extension: Option<&str>,
    max_edge: u32,
    limits: Limits,
) -> Result<Staged, DecodeError> {
    let max_edge = max_edge.max(1);
    let format = detect_named(bytes, extension)?;
    #[cfg(target_os = "macos")]
    if let Some(codec) = apple_thumbnail_codec(format)
        && let Ok((raster, source)) = readers::apple_thumbnail(bytes, codec, max_edge, limits)
    {
        return Ok(Staged::new(raster, source));
    }
    let image = decode_working_named(bytes, extension, limits)?;
    let (w, h) = (image.width(), image.height());
    let longest = w.max(h);
    if longest <= max_edge {
        return staged_from_decoded(&image);
    }
    let (tw, th) = thumbnail_dimensions(w, h, max_edge);
    let downscaled = downscale_rgba_f16(image.pixels(), w, h, tw, th);
    let raster = raster::Raster::new(tw, th, 4, Samples::F16(downscaled))?;
    let resolved = color_management::already_in_working_space(*image.source().signal());
    let source = raster::Source {
        encoding: image.source().clone(),
        resolved,
        orientation: image::metadata::Orientation::NoTransforms,
        gain_map: None,
    };
    Ok(Staged::new(raster, source))
}

#[cfg(target_os = "macos")]
const fn apple_thumbnail_codec(format: Format) -> Option<&'static str> {
    match format {
        Format::Heif => Some("heif"),
        Format::Png => Some("png"),
        Format::Raw(_) => Some("raw"),
        Format::Image(ImageFormat::Jpeg) => Some("jpeg"),
        Format::Image(ImageFormat::Tiff) => Some("tiff"),
        Format::Image(ImageFormat::WebP) => Some("webp"),
        Format::Image(ImageFormat::Gif) => Some("gif"),
        Format::Image(ImageFormat::Bmp) => Some("bmp"),
        Format::Image(ImageFormat::Ico) => Some("ico"),
        _ => None,
    }
}

fn staged_from_decoded(image: &DecodedImage) -> Result<Staged, DecodeError> {
    let bits: Vec<u16> = image.pixels().iter().map(|v| v.to_bits()).collect();
    let raster = raster::Raster::new(image.width(), image.height(), 4, Samples::F16(bits))?;
    let resolved = color_management::already_in_working_space(*image.source().signal());
    let source = raster::Source {
        encoding: image.source().clone(),
        resolved,
        orientation: image::metadata::Orientation::NoTransforms,
        gain_map: None,
    };
    Ok(Staged::new(raster, source))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "positive aspect-scaled dimensions bounded by max_edge"
)]
fn thumbnail_dimensions(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    let scale = f64::from(max_edge) / f64::from(longest);
    let tw = ((f64::from(width) * scale).round() as u32).clamp(1, max_edge);
    let th = ((f64::from(height) * scale).round() as u32).clamp(1, max_edge);
    (tw, th)
}

/// Linear-light area-box downscaler for straight-alpha RGBA f16 working-space images.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "bounded pixel coordinates and positive box weights"
)]
fn downscale_rgba_f16(
    src: &[decoded_image::f16],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u16> {
    let mut out = vec![0_u16; dst_w as usize * dst_h as usize * 4];
    let ratio_x = f64::from(src_w) / f64::from(dst_w);
    let ratio_y = f64::from(src_h) / f64::from(dst_h);
    let sw = src_w as usize;
    let sh = src_h as usize;
    for dy in 0..dst_h as usize {
        let y0 = ((dy as f64 * ratio_y).floor() as usize).min(sh - 1);
        let y1 = (((dy + 1) as f64 * ratio_y).ceil() as usize).clamp(y0 + 1, sh);
        for dx in 0..dst_w as usize {
            let x0 = ((dx as f64 * ratio_x).floor() as usize).min(sw - 1);
            let x1 = (((dx + 1) as f64 * ratio_x).ceil() as usize).clamp(x0 + 1, sw);
            let mut sum = [0.0_f32; 4];
            let mut count = 0.0_f32;
            for sy in y0..y1 {
                let row = sy * sw;
                for sx in x0..x1 {
                    let base = (row + sx) * 4;
                    let a = src[base + 3].to_f32();
                    sum[0] = src[base].to_f32().mul_add(a, sum[0]);
                    sum[1] = src[base + 1].to_f32().mul_add(a, sum[1]);
                    sum[2] = src[base + 2].to_f32().mul_add(a, sum[2]);
                    sum[3] += a;
                    count += 1.0;
                }
            }
            let inv = if count > 0.0 { 1.0 / count } else { 0.0 };
            let alpha = sum[3] * inv;
            let dst = (dy * dst_w as usize + dx) * 4;
            if alpha > 1e-6 {
                let inv_a = 1.0 / sum[3];
                out[dst] = decoded_image::f16::from_f32(sum[0] * inv_a).to_bits();
                out[dst + 1] = decoded_image::f16::from_f32(sum[1] * inv_a).to_bits();
                out[dst + 2] = decoded_image::f16::from_f32(sum[2] * inv_a).to_bits();
                out[dst + 3] = decoded_image::f16::from_f32(alpha).to_bits();
            } else {
                out[dst..dst + 4].fill(0);
            }
        }
    }
    out
}

/// Runs the codec on all of `bytes` and stops before the colour conversion.
fn decode_whole(bytes: &[u8], extension: Option<&str>, limits: Limits) -> Result<Staged, DecodeError> {
    let (raster, source) = match detect_named(bytes, extension)? {
        Format::Png => readers::png(bytes, limits)?,
        Format::OpenExr => openexr::exr(bytes, limits)?,
        Format::Jpeg2000 => readers::jpeg2000(bytes, limits)?,
        Format::Psd => readers::psd(bytes, limits)?,
        Format::Raw(format) => readers::raw(bytes, format, limits)?,
        Format::Svg => readers::svg(bytes, false, limits)?,
        Format::Svgz => readers::svg(bytes, true, limits)?,
        #[cfg(target_os = "macos")]
        Format::Heif => readers::heif(bytes, limits)?,
        #[cfg(not(target_os = "macos"))]
        Format::Heif => return Err(DecodeError::Deferred(Deferred::Heif)),
        Format::Avif => avif::avif(bytes, limits)?,
        Format::JpegXl => jpeg_xl::jpeg_xl(bytes, limits)?,
        Format::Image(ImageFormat::Tiff) if packed_tiff::needs_unpacking(bytes) => {
            packed_tiff::tiff(bytes, limits)?
        }
        Format::Image(format) => readers::image_crate(bytes, format, None, limits)?,
    };
    Ok(Staged::new(raster, source))
}
