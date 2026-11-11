//! JPEG XL through `jxl-oxide` 0.12.6 with its `rayon` pool (decision D11).
//!
//! Samples come from `Render::stream`, which applies the orientation, appends alpha and composites spot colour
//! channels over the colour channels, as libjxl renders them. `image_all_channels` does none of the compositing:
//! measured on the conformance file `spot`, it leaves the image 34 ΔE away from libjxl's reference.
//! When none of that applies (an upright image whose planes are floats, with alpha at most), the planes are read
//! directly, on every core: they are the stream's samples, and the stream writes them one at a time on one thread.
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
use color_management::{Declaration, InterpolatedCurve, resolve};
use decoded_image::SourceEncoding;
use image::metadata::Orientation;
use jxl_oxide::color::{
    ColourEncoding, ColourSpace, EnumColourEncoding, Primaries, RenderingIntent, TransferFunction, WhitePoint,
};
use jxl_oxide::image::BitDepth;
use jxl_oxide::{ExtraChannel, JxlImage, Render};

use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits};

#[cfg(test)]
mod tests;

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
    let (width, height, channels) = {
        let stream = render.stream();
        (stream.width(), stream.height(), stream.channels() as usize)
    };
    let count = usize::try_from(u64::from(width) * u64::from(height))
        .ok()
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or(DecodeError::Layout("JPEG XL sample count"))?;
    let mut samples = vec![0.0_f32; count];
    if !interleave_planes(&render, width as usize, channels, &mut samples)
        && render.stream().write_to_buffer(&mut samples) != count
    {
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

/// The planes of `render` when they are the image as its stream writes it: one float plane per channel, colour
/// then alpha, each of the image's own size, upright, and no other extra channel. A spot colour would be composited
/// over the colour, which only the stream does.
fn stream_planes(render: &Render, width: usize, height: usize, channels: usize) -> Option<Vec<&[f32]>> {
    let (extra, extra_planes) = render.extra_channels();
    if render.orientation() != 1 || extra.len() > 1 || !extra.iter().all(ExtraChannel::is_alpha) {
        return None;
    }
    let planes = render
        .color_channels()
        .iter()
        .chain(extra_planes)
        .map(|plane| {
            let grid = plane.as_float()?;
            let fits = grid.width() == width && grid.height() == height && grid.buf().len() == width * height;
            fits.then(|| grid.buf())
        })
        .collect::<Option<Vec<_>>>()?;
    (planes.len() == channels).then_some(planes)
}

/// Fills `samples` from the render's planes on every core, and says whether it did (lot B3). The stream of
/// `jxl-oxide` writes one sample at a time on one thread: a third of the time of a 100 MP decode.
///
/// The planes are read directly only when [`stream_planes`] finds them laid out as the stream would write them,
/// and when the first row they give is, bit for bit, the first row of the stream: the public API does not say
/// whether a plane is offset in the frame, and an offset plane would show there.
fn interleave_planes(render: &Render, width: usize, channels: usize, samples: &mut [f32]) -> bool {
    let row_samples = width * channels;
    if row_samples == 0 {
        return false;
    }
    let Some(planes) = stream_planes(render, width, samples.len() / row_samples, channels) else {
        return false;
    };
    let mut first = vec![0.0_f32; row_samples];
    let same_first_row = render.stream().write_to_buffer(&mut first) == row_samples
        && first.chunks_exact(channels).enumerate().all(|(x, pixel)| {
            pixel
                .iter()
                .zip(&planes)
                .all(|(sample, plane)| sample.to_bits() == plane[x].to_bits())
        });
    if !same_first_row {
        return false;
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    let band_rows = (samples.len() / row_samples).div_ceil(threads).max(1);
    let planes = &planes;
    std::thread::scope(|scope| {
        for (band, output) in samples.chunks_mut(band_rows * row_samples).enumerate() {
            scope.spawn(move || {
                for (row, output_row) in output.chunks_exact_mut(row_samples).enumerate() {
                    let start = (band * band_rows + row) * width;
                    for (channel, plane) in planes.iter().enumerate() {
                        let source = &plane[start..start + width];
                        for (pixel, &sample) in output_row.chunks_exact_mut(channels).zip(source) {
                            pixel[channel] = sample;
                        }
                    }
                }
            });
        }
    });
    true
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

/// Signed PQ → linear, 1.0 at 203 cd/m², on the colour channels. The EOTF costs two powers: it is read from an
/// interpolated curve (lot B3), and computed only for a magnitude above 1, which it clamps. Bands run in parallel.
#[allow(
    clippy::cast_possible_truncation,
    reason = "working-space values are stored as f32"
)]
fn pq_to_linear(samples: &mut [f32], channels: usize) {
    let eotf = |signal: f64| pq_eotf_nits(signal) / REFERENCE_WHITE_NITS;
    let curve = &InterpolatedCurve::new(eotf);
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
                        let magnitude = value.abs();
                        let linear = curve
                            .eval(magnitude)
                            .unwrap_or_else(|| eotf(f64::from(magnitude)) as f32);
                        *value = linear.copysign(*value);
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
