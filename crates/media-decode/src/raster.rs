//! Decoded samples at the codec's own depth, and their conversion into a [`DecodedImage`].
//!
//! Every reader hands over a [`Raster`]: 1 to 4 interleaved channels (gray, gray + alpha, RGB, RGBA) of 8-bit,
//! 16-bit or float samples. Integer samples are normalised to [0, 1]; float samples pass unchanged. Nothing is
//! narrowed to 8 bits on the way.

use color_management::Resolved;
use decoded_image::{DecodedImage, SourceEncoding, f16};
use image::metadata::Orientation;

use crate::DecodeError;

/// Largest finite f16: values beyond it are clamped rather than turned into infinities.
const F16_MAX: f32 = 65_504.0;
/// Channels per output pixel: straight-alpha RGBA. Rows convert as a batch, so the lookup-table path calls
/// `moxcms` once per row.
const CHANNELS_OUT: usize = 4;

/// Samples as the codec produced them.
#[derive(Debug, Clone, PartialEq)]
pub enum Samples {
    U8(Vec<u8>),
    U16(Vec<u16>),
    /// Half floats as bit patterns, as platform decoders write them.
    F16(Vec<u16>),
    F32(Vec<f32>),
}

impl Samples {
    const fn len(&self) -> usize {
        match self {
            Self::U8(values) => values.len(),
            Self::U16(values) | Self::F16(values) => values.len(),
            Self::F32(values) => values.len(),
        }
    }

    fn get(&self, index: usize) -> f32 {
        match self {
            Self::U8(values) => f32::from(values[index]) / f32::from(u8::MAX),
            Self::U16(values) => f32::from(values[index]) / f32::from(u16::MAX),
            Self::F16(values) => f16::from_bits(values[index]).to_f32(),
            Self::F32(values) => values[index],
        }
    }
}

/// An image's samples before colour management.
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    width: u32,
    height: u32,
    channels: usize,
    samples: Samples,
}

impl Raster {
    /// # Errors
    ///
    /// Returns [`DecodeError::Layout`] for 0 or more than 4 channels, or a sample count that does not match.
    pub fn new(width: u32, height: u32, channels: usize, samples: Samples) -> Result<Self, DecodeError> {
        let expected = usize::try_from(u64::from(width) * u64::from(height))
            .ok()
            .and_then(|pixels| pixels.checked_mul(channels));
        if !(1..=4).contains(&channels) || expected != Some(samples.len()) || width == 0 || height == 0 {
            return Err(DecodeError::Layout("sample count does not match the dimensions"));
        }
        Ok(Self {
            width,
            height,
            channels,
            samples,
        })
    }

    /// RGB signal and alpha of one pixel. Gray is replicated; a missing alpha is opaque.
    fn pixel(&self, index: usize) -> ([f32; 3], f32) {
        let base = index * self.channels;
        let sample = |offset: usize| self.samples.get(base + offset);
        match self.channels {
            1 => ([sample(0); 3], 1.0),
            2 => ([sample(0); 3], sample(1)),
            3 => ([sample(0), sample(1), sample(2)], 1.0),
            _ => ([sample(0), sample(1), sample(2)], sample(3)),
        }
    }
}

/// What the reader knows about the source, besides its samples.
pub struct Source {
    pub encoding: SourceEncoding,
    pub resolved: Resolved,
    pub orientation: Orientation,
}

/// Converts `raster` into the working space and applies the orientation.
///
/// NaN becomes 0 and magnitudes beyond the f16 range are clamped, since the contract forbids NaN and the renderer
/// expects finite values.
///
/// # Errors
///
/// Returns a [`DecodeError`] when the conversion fails or the result breaks the decoding contract.
pub fn finish(raster: &Raster, source: Source) -> Result<DecodedImage, DecodeError> {
    let width = usize::try_from(raster.width).map_err(|_| DecodeError::Layout("width"))?;
    let height = usize::try_from(raster.height).map_err(|_| DecodeError::Layout("height"))?;
    let mut pixels = vec![f16::ZERO; width * height * CHANNELS_OUT];
    let mut row = vec![0.0_f32; width * 3];
    let mut peak = 0.0_f32;
    for (y, output_row) in pixels.chunks_exact_mut(width * CHANNELS_OUT).enumerate() {
        for (x, rgb) in row.chunks_exact_mut(3).enumerate() {
            rgb.copy_from_slice(&raster.pixel(y * width + x).0);
        }
        source.resolved.conversion().convert(&mut row)?;
        for (x, (output, rgb)) in output_row
            .chunks_exact_mut(CHANNELS_OUT)
            .zip(row.chunks_exact(3))
            .enumerate()
        {
            let alpha = raster.pixel(y * width + x).1;
            for (channel, value) in output.iter_mut().zip([rgb[0], rgb[1], rgb[2], alpha]) {
                let value = if value.is_nan() {
                    0.0
                } else {
                    value.clamp(-F16_MAX, F16_MAX)
                };
                *channel = f16::from_f32(value);
            }
            peak = peak.max(sanitised_max(rgb));
        }
    }
    let (pixels, width, height) = orient(pixels, raster.width, raster.height, source.orientation);
    let working = DecodedImage::working_description(content_peak(peak))?;
    Ok(DecodedImage::new(
        width,
        height,
        pixels,
        source.encoding,
        working,
        None,
    )?)
}

/// Peaks within one f16 step of reference white are SDR white that colour conversion rounded up (ICC colorants are
/// s15Fixed16), not highlights.
const SDR_WHITE_TOLERANCE: f32 = 2e-3;

/// The relative peak the working description records: 1.0 for SDR content.
fn content_peak(peak: f32) -> f32 {
    if peak <= 1.0 + SDR_WHITE_TOLERANCE {
        1.0
    } else {
        peak
    }
}

fn sanitised_max(rgb: &[f32]) -> f32 {
    rgb.iter()
        .filter(|v| v.is_finite())
        .fold(0.0_f32, |peak, &v| peak.max(v.min(F16_MAX)))
}

/// Applies an EXIF orientation to RGBA pixels.
#[must_use]
pub fn orient(pixels: Vec<f16>, width: u32, height: u32, orientation: Orientation) -> (Vec<f16>, u32, u32) {
    if orientation == Orientation::NoTransforms {
        return (pixels, width, height);
    }
    let (w, h) = (width as usize, height as usize);
    let swaps = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let out_width = if swaps { h } else { w };
    let mut out = vec![f16::ZERO; pixels.len()];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = match orientation {
                Orientation::NoTransforms => (x, y),
                Orientation::FlipHorizontal => (w - 1 - x, y),
                Orientation::FlipVertical => (x, h - 1 - y),
                Orientation::Rotate180 => (w - 1 - x, h - 1 - y),
                Orientation::Rotate90 => (h - 1 - y, x),
                Orientation::Rotate270 => (y, w - 1 - x),
                Orientation::Rotate90FlipH => (y, x),
                Orientation::Rotate270FlipH => (h - 1 - y, w - 1 - x),
            };
            let from = (y * w + x) * CHANNELS_OUT;
            let to = (dy * out_width + dx) * CHANNELS_OUT;
            out[to..to + CHANNELS_OUT].copy_from_slice(&pixels[from..from + CHANNELS_OUT]);
        }
    }
    if swaps {
        (out, height, width)
    } else {
        (out, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::content_peak;

    #[test]
    fn rounding_above_white_is_not_hdr() {
        // Regression: ICC-converted SDR photos peaked at 1.0006 and were described as HDR.
        assert!((content_peak(1.000_6) - 1.0).abs() < f32::EPSILON);
        assert!((content_peak(0.4) - 1.0).abs() < f32::EPSILON);
        assert!((content_peak(1.01) - 1.01).abs() < f32::EPSILON);
    }
}
