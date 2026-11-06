//! Container readers: PNG through `png` (for `cICP`), and the other formats of the `image` crate through its decoders.

use std::io::Cursor;

use atlas_color_core::primaries::Primaries;
use atlas_jpeg2000_codec::Jpeg2000Colour;
use atlas_raw_preview_codec::RawFormat;
use color_management::{Declaration, FormatDefault, resolve};
use decoded_image::SourceEncoding;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

#[cfg(target_os = "macos")]
use crate::gain_map;
use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits, ultra_hdr};

/// PNG with its `cICP`, `iCCP`, `sRGB`, `cLLI` and `eXIf` chunks. Palette, transparency and depths below 8 bits
/// are expanded to 8 bits; 16-bit samples stay 16-bit.
pub fn png(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| DecodeError::Png(e.to_string()))?;
    let info = reader.info();
    limits.check(info.width, info.height)?;
    let bits = info.bit_depth as u8;
    let cicp = info.coding_independent_code_points;
    let icc = info.icc_profile.as_deref().map(<[u8]>::to_vec);
    let named_srgb = info.srgb.is_some();
    #[allow(
        clippy::cast_precision_loss,
        reason = "cLLI is a u32 in 0.0001 cd/m², far within f32 precision needs"
    )]
    let content_peak = info
        .content_light_level
        .map(|level| level.max_content_light_level as f32 / 10_000.0)
        .filter(|nits| *nits > 0.0);
    let orientation = info
        .exif_metadata
        .as_deref()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);
    let size = reader
        .output_buffer_size()
        .ok_or(DecodeError::Layout("PNG output size"))?;
    let mut buffer = vec![0; size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|e| DecodeError::Png(e.to_string()))?;
    buffer.truncate(frame.buffer_size());
    let channels = frame.color_type.samples();
    let samples = match frame.bit_depth {
        png::BitDepth::Sixteen => Samples::U16(
            buffer
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect(),
        ),
        png::BitDepth::Eight => Samples::U8(buffer),
        _ => return Err(DecodeError::Layout("PNG depth after expansion")),
    };
    let raster = Raster::new(frame.width, frame.height, channels, samples)?;
    let declaration = match (&cicp, &icc) {
        (Some(c), _) => Declaration::Cicp {
            primaries: c.color_primaries,
            transfer: c.transfer_function,
            matrix: c.matrix_coefficients,
            full_range: c.is_video_full_range_image,
        },
        (None, Some(profile)) => Declaration::Icc(profile),
        (None, None) if named_srgb => Declaration::NamedSrgb,
        (None, None) => Declaration::Absent(FormatDefault::Srgb),
    };
    let resolved = resolve(declaration);
    let encoding = SourceEncoding::new("png", bits, false, resolved.signal(), content_peak)?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation,
            gain_map: None,
        },
    ))
}

/// JPEG 2000 at full resolution and full precision, with its `colr` box.
pub fn jpeg2000(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let mut decoded = atlas_jpeg2000_codec::decode_jpeg2000_samples(bytes, limits.max_pixels)?;
    // Samples are integers of limited range: what lossy wavelets ring past it is no highlight. OpenJPEG clamps too.
    for sample in &mut decoded.samples {
        *sample = sample.clamp(0.0, 1.0);
    }
    let raster = Raster::new(
        decoded.width,
        decoded.height,
        usize::from(decoded.channels),
        Samples::F32(decoded.samples),
    )?;
    // Enumerated greyscale is sRGB-encoded grey in JP2 (ISO/IEC 15444-1 I.5.3.3), replicated to RGB.
    let declaration = match &decoded.colour {
        Jpeg2000Colour::Srgb | Jpeg2000Colour::Gray => Declaration::NamedSrgb,
        Jpeg2000Colour::Icc(profile) => Declaration::Icc(profile),
        Jpeg2000Colour::Unspecified => Declaration::Absent(FormatDefault::Srgb),
    };
    let resolved = resolve(declaration);
    let encoding = SourceEncoding::new(
        "jpeg2000",
        decoded.metadata.bit_depth,
        false,
        resolved.signal(),
        None,
    )?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation: Orientation::NoTransforms,
            gain_map: None,
        },
    ))
}

/// A Photoshop document's flattened composite at its own depth, with its ICC profile (image resource 1039).
pub fn psd(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let decoded = atlas_psd_codec::decode_psd_samples(bytes, limits.max_pixels)?;
    let raster = Raster::new(decoded.width, decoded.height, 4, Samples::U16(decoded.rgba))?;
    let declaration = decoded
        .icc_profile
        .as_deref()
        .map_or(Declaration::Absent(FormatDefault::Srgb), Declaration::Icc);
    let resolved = resolve(declaration);
    let bits = u8::try_from(decoded.metadata.depth).map_err(|_| DecodeError::Layout("PSD depth"))?;
    let encoding = SourceEncoding::new("psd", bits, false, resolved.signal(), None)?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation: Orientation::NoTransforms,
            gain_map: None,
        },
    ))
}

/// The largest JPEG embedded in a RAW file, through the JPEG path: its own ICC profile and EXIF orientation.
pub fn raw(bytes: &[u8], format: RawFormat, limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let (_, jpeg) = atlas_raw_preview_codec::largest_embedded_jpeg(bytes, format, limits.max_pixels)?;
    image_crate(jpeg, ImageFormat::Jpeg, Some("raw-preview"), limits)
}

/// SVG rendered at its intrinsic size by `resvg`, an 8-bit sRGB raster by nature.
pub fn svg(bytes: &[u8], compressed: bool, limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let svg_error = |e: atlas_svg_codec::SvgDecodeError| DecodeError::Svg(e.to_string());
    let metadata = if compressed {
        atlas_svg_codec::inspect_svgz(bytes, limits.max_pixels)
    } else {
        atlas_svg_codec::inspect_svg(bytes, limits.max_pixels)
    }
    .map_err(svg_error)?;
    limits.check(metadata.width, metadata.height)?;
    let edge =
        u16::try_from(metadata.width.max(metadata.height)).map_err(|_| DecodeError::TooManyPixels {
            width: metadata.width,
            height: metadata.height,
        })?;
    let rendered = if compressed {
        atlas_svg_codec::render_svgz_preview(bytes, edge, limits.max_pixels)
    } else {
        atlas_svg_codec::render_svg_preview(bytes, edge, limits.max_pixels)
    }
    .map_err(svg_error)?;
    let raster = Raster::new(rendered.width, rendered.height, 4, Samples::U8(rendered.rgba))?;
    // SVG colours are sRGB by specification; nothing in the file says otherwise.
    let resolved = resolve(Declaration::Absent(FormatDefault::Srgb));
    let codec = if compressed { "svgz" } else { "svg" };
    let encoding = SourceEncoding::new(codec, 8, false, resolved.signal(), None)?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation: Orientation::NoTransforms,
            gain_map: None,
        },
    ))
}

/// HEIC and HEIF through `ImageIO`, drawn by `ColorSync` into half-float extended linear Rec.2020: the samples
/// arrive in the working space, PQ and HLG with reference white at 1.0 like the working space itself.
#[cfg(target_os = "macos")]
pub fn heif(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let decoded = atlas_platform_image_codec::decode_apple_float(bytes, limits.max_pixels)
        .map_err(|e| DecodeError::Platform(e.to_string()))?;
    let raster = Raster::new(decoded.width, decoded.height, 4, Samples::F16(decoded.rgba_f16))?;
    let signal = decoded
        .icc_profile
        .as_deref()
        .and_then(|profile| decoded_image::IccSummary::new(profile, false).ok())
        .map_or(
            decoded_image::ColorSignal::Assumed(decoded_image::AssumedColor::SrgbDefault),
            decoded_image::ColorSignal::Icc,
        );
    let resolved = color_management::already_in_working_space(signal);
    let bits = decoded
        .source_bits
        .filter(|bits| (1..=16).contains(bits))
        .unwrap_or(8);
    let encoding = SourceEncoding::new("heif", bits, false, resolved.signal(), None)?;
    let orientation = Orientation::from_exif(decoded.orientation_exif).unwrap_or(Orientation::NoTransforms);
    let base = decoded
        .icc_profile
        .as_deref()
        .and_then(|profile| resolve(Declaration::Icc(profile)).primaries())
        .unwrap_or(Primaries::Rec2020);
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation,
            gain_map: gain_map::from_image_io(bytes, base, limits),
        },
    ))
}

/// The `image` crate's allocation limit, 512 MiB by default, for the largest source `limits` allows: its four channels
/// of 32-bit floats, as a float TIFF decodes. It refused a 100 MP float TIFF otherwise.
fn allocation_limits(limits: Limits) -> image::Limits {
    let mut allocation = image::Limits::default();
    allocation.max_alloc = Some(limits.max_pixels.saturating_mul(16));
    allocation
}

/// Any other format the `image` crate decodes, with its ICC profile and orientation. `codec` overrides the name
/// recorded in the source encoding.
pub fn image_crate(
    bytes: &[u8],
    format: ImageFormat,
    codec: Option<&'static str>,
    limits: Limits,
) -> Result<(Raster, Source), DecodeError> {
    let image_error = |e: image::ImageError| DecodeError::Image(e.to_string());
    let mut reader = ImageReader::new(Cursor::new(bytes));
    reader.set_format(format);
    reader.limits(allocation_limits(limits));
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    let (width, height) = decoder.dimensions();
    limits.check(width, height)?;
    let icc = decoder.icc_profile().ok().flatten();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let image = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    let (width, height) = (image.width(), image.height());
    let (channels, bits, float, samples) = match image {
        DynamicImage::ImageLuma8(buffer) => (1, 8, false, Samples::U8(buffer.into_raw())),
        DynamicImage::ImageLumaA8(buffer) => (2, 8, false, Samples::U8(buffer.into_raw())),
        DynamicImage::ImageRgb8(buffer) => (3, 8, false, Samples::U8(buffer.into_raw())),
        DynamicImage::ImageRgba8(buffer) => (4, 8, false, Samples::U8(buffer.into_raw())),
        DynamicImage::ImageLuma16(buffer) => (1, 16, false, Samples::U16(buffer.into_raw())),
        DynamicImage::ImageLumaA16(buffer) => (2, 16, false, Samples::U16(buffer.into_raw())),
        DynamicImage::ImageRgb16(buffer) => (3, 16, false, Samples::U16(buffer.into_raw())),
        DynamicImage::ImageRgba16(buffer) => (4, 16, false, Samples::U16(buffer.into_raw())),
        DynamicImage::ImageRgb32F(buffer) => (3, 32, true, Samples::F32(buffer.into_raw())),
        other => (4, 32, true, Samples::F32(other.into_rgba32f().into_raw())),
    };
    let raster = Raster::new(width, height, channels, samples)?;
    // Float samples without a profile are scene-linear by convention (Radiance HDR, float TIFF), not sRGB signals.
    let declaration = match &icc {
        Some(profile) => Declaration::Icc(profile),
        None if float => Declaration::Absent(FormatDefault::LinearRec709),
        None => Declaration::Absent(FormatDefault::Srgb),
    };
    let resolved = resolve(declaration);
    let gain_map = (format == ImageFormat::Jpeg && codec.is_none())
        .then(|| ultra_hdr::gain_map(bytes, resolved.primaries().unwrap_or(Primaries::Rec2020), limits))
        .flatten();
    let encoding = SourceEncoding::new(
        codec.unwrap_or_else(|| codec_name(format)),
        bits,
        float,
        resolved.signal(),
        None,
    )?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation,
            gain_map,
        },
    ))
}

const fn codec_name(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Tiff => "tiff",
        ImageFormat::WebP => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Ico => "ico",
        ImageFormat::Tga => "tga",
        ImageFormat::Pnm => "pnm",
        ImageFormat::Qoi => "qoi",
        ImageFormat::Dds => "dds",
        ImageFormat::Farbfeld => "farbfeld",
        ImageFormat::Hdr => "radiance-hdr",
        ImageFormat::Png => "png",
        ImageFormat::OpenExr => "openexr",
        _ => "image",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_crate_may_allocate_the_largest_source_allowed() {
        let allowed = Limits::default().max_pixels * 16;
        assert_eq!(allocation_limits(Limits::default()).max_alloc, Some(allowed));
    }
}
