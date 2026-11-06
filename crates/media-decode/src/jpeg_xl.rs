//! JPEG XL through `jxl-oxide` 0.12.6 with its `rayon` pool (decision D11).
//!
//! Samples come from `Render::stream`, which applies the orientation, appends alpha and composites spot colour
//! channels over the colour channels, as libjxl renders them. `image_all_channels` does none of the compositing:
//! measured on the conformance file `spot`, it leaves the image 34 ΔE away from libjxl's reference.
//!
//! An image coded in XYB renders with sRGB primaries, unclamped, and `color-management` takes it to Rec.2020.
//! `jxl-oxide` 0.12.6 converts XYB through linear sRGB and clamps it to [0, 1] before any other primaries, which
//! halves saturated Rec.2020 colours. An SDR image renders linear. An HDR image renders as PQ, decoded here with
//! its sign: a linear target is tone-mapped to 255 cd/m² when `intensity_target` is higher, which libjxl does not
//! do (it keeps 1.0 at `intensity_target`).
//!
//! An image coded in integers outside XYB is clamped to its nominal range, [0, 2ⁿ − 1]: lossy modular coding leaves
//! samples beyond it (half the pixels of the conformance file `sunset_logo`, up to 1.41), which libjxl's integer
//! output and `ImageIO` clamp, and which would otherwise show as ΔE 8.5 against its reference.

use std::io::Cursor;

use atlas_color_core::transfer::{REFERENCE_WHITE_NITS, pq_eotf_nits};
use color_management::{Declaration, resolve};
use decoded_image::SourceEncoding;
use image::metadata::Orientation;
use jxl_oxide::JxlImage;
use jxl_oxide::color::{
    ColourEncoding, ColourSpace, EnumColourEncoding, Primaries, RenderingIntent, TransferFunction, WhitePoint,
};
use jxl_oxide::image::BitDepth;

use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits};

/// The first keyframe of a JPEG XL codestream or container, as float samples at the codec's own precision.
pub fn jpeg_xl(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let jxl_error = |e: Box<dyn std::error::Error + Send + Sync>| DecodeError::JpegXl(e.to_string());
    let mut image = JxlImage::builder().read(Cursor::new(bytes)).map_err(jxl_error)?;
    limits.check(image.width(), image.height())?;
    if image.pixel_format().has_black() {
        return Err(DecodeError::JpegXl("CMYK is not decoded".to_owned()));
    }
    let header = &image.image_header().metadata;
    let target = match (header.xyb_encoded && !header.grayscale(), header) {
        (false, _) => Target::Original,
        (true, h)
            if matches!(&h.colour_encoding, ColourEncoding::Enum(e) if e.is_hdr())
                || h.tone_mapping.intensity_target > 255.0 =>
        {
            Target::PqSrgb
        }
        (true, _) => Target::LinearSrgb,
    };
    if let Some(tf) = target.transfer() {
        image.request_color_encoding(EnumColourEncoding {
            colour_space: ColourSpace::Rgb,
            white_point: WhitePoint::D65,
            primaries: Primaries::Srgb,
            tf,
            rendering_intent: RenderingIntent::Relative,
        });
    }
    let metadata = &image.image_header().metadata;
    let render = image.render_frame(0).map_err(jxl_error)?;
    let mut stream = render.stream();
    let (width, height) = (stream.width(), stream.height());
    let channels = stream.channels() as usize;
    let count = usize::try_from(u64::from(width) * u64::from(height))
        .ok()
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or(DecodeError::Layout("JPEG XL sample count"))?;
    let mut samples = vec![0.0_f32; count];
    if stream.write_to_buffer(&mut samples) != count {
        return Err(DecodeError::JpegXl("the render ended early".to_owned()));
    }
    let associated = metadata
        .ec_info
        .iter()
        .find(|channel| channel.is_alpha())
        .and_then(jxl_oxide::image::ExtraChannelInfo::alpha_associated)
        .unwrap_or(false);
    let integer = matches!(metadata.bit_depth, BitDepth::IntegerSample { .. });
    if integer && target == Target::Original {
        for value in &mut samples {
            *value = value.clamp(0.0, 1.0);
        }
    }
    if associated && channels.is_multiple_of(2) {
        unpremultiply(&mut samples, channels);
    }
    if target == Target::PqSrgb {
        pq_to_linear(&mut samples, channels);
    }
    let raster = Raster::new(width, height, channels, Samples::F32(samples))?;
    // A non-XYB image renders in its own colour space, so its original profile describes it. `rendered_icc()`
    // synthesises a profile instead, with wrong colorants for an ICC-tagged image (measured with 0.12.6).
    let rendered_icc;
    let declaration = match (image.rendered_cicp(), image.original_icc()) {
        _ if target != Target::Original => Declaration::Cicp {
            primaries: 1,
            transfer: 8,
            matrix: 0,
            full_range: true,
        },
        (_, Some(original)) if !metadata.xyb_encoded => Declaration::Icc(original),
        (Some([primaries, transfer, matrix, range]), _) => Declaration::Cicp {
            primaries,
            transfer,
            matrix,
            full_range: range != 0,
        },
        (None, _) => {
            rendered_icc = image.rendered_icc();
            Declaration::Icc(&rendered_icc)
        }
    };
    let resolved = resolve(declaration);
    let (bits, float) = match metadata.bit_depth {
        BitDepth::IntegerSample { bits_per_sample } => (bits_per_sample, false),
        BitDepth::FloatSample { bits_per_sample, .. } => (bits_per_sample, true),
    };
    let bits = u8::try_from(bits).map_err(|_| DecodeError::Layout("JPEG XL bit depth"))?;
    let encoding = SourceEncoding::new("jpeg-xl", bits, float, resolved.signal(), None)?;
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

/// What `jxl-oxide` renders to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The image's own colour encoding: samples coded in it already.
    Original,
    /// XYB, SDR: linear with sRGB primaries, 1.0 at SDR white.
    LinearSrgb,
    /// XYB, HDR: PQ with sRGB primaries, negative outside the sRGB gamut.
    PqSrgb,
}

impl Target {
    const fn transfer(self) -> Option<TransferFunction> {
        match self {
            Self::Original => None,
            Self::LinearSrgb => Some(TransferFunction::Linear),
            Self::PqSrgb => Some(TransferFunction::Pq),
        }
    }
}

/// Signed PQ → linear, 1.0 at 203 cd/m², on the colour channels. Bands run in parallel: the EOTF costs two powers
/// per sample.
#[allow(
    clippy::cast_possible_truncation,
    reason = "working-space values are stored as f32"
)]
fn pq_to_linear(samples: &mut [f32], channels: usize) {
    let colour = if channels.is_multiple_of(2) {
        channels - 1
    } else {
        channels
    };
    let pixels = samples.len() / channels;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    let per_band = pixels.div_ceil(threads).max(1) * channels;
    std::thread::scope(|scope| {
        for band in samples.chunks_mut(per_band) {
            scope.spawn(move || {
                for pixel in band.chunks_exact_mut(channels) {
                    for value in &mut pixel[..colour] {
                        let nits = pq_eotf_nits(f64::from(value.abs()));
                        *value = (nits / REFERENCE_WHITE_NITS).copysign(f64::from(*value)) as f32;
                    }
                }
            });
        }
    });
}

/// Divides colour by alpha where alpha is positive: the working space holds straight alpha.
fn unpremultiply(samples: &mut [f32], channels: usize) {
    for pixel in samples.chunks_exact_mut(channels) {
        let (colour, alpha) = pixel.split_at_mut(channels - 1);
        if alpha[0] > 0.0 {
            for value in colour {
                *value /= alpha[0];
            }
        }
    }
}
