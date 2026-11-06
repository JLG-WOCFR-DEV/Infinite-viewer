//! Decoded samples at the codec's own depth, and their conversion into a [`DecodedImage`].
//!
//! Every reader hands over a [`Raster`]: 1 to 4 interleaved channels (gray, gray + alpha, RGB, RGBA) of 8-bit,
//! 16-bit or float samples. Integer samples are normalised to [0, 1]; float samples pass unchanged. Nothing is
//! narrowed to 8 bits on the way.

use color_management::{Prepared, Resolved, Row, SampleKind};
use decoded_image::{DecodedImage, GainMap, SourceEncoding, f16};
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
    #[cfg_attr(
        not(target_os = "macos"),
        allow(dead_code, reason = "only `ImageIO` hands samples over this way so far")
    )]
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

    const fn kind(&self) -> SampleKind {
        match self {
            Self::U8(_) => SampleKind::U8,
            Self::U16(_) => SampleKind::U16,
            Self::F16(_) | Self::F32(_) => SampleKind::Float,
        }
    }

    fn row(&self, range: std::ops::Range<usize>) -> Row<'_> {
        match self {
            Self::U8(values) => Row::U8(&values[range]),
            Self::U16(values) => Row::U16(&values[range]),
            Self::F16(values) => Row::F16(&values[range]),
            Self::F32(values) => Row::F32(&values[range]),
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
}

/// What the reader knows about the source, besides its samples.
pub struct Source {
    pub encoding: SourceEncoding,
    pub resolved: Resolved,
    pub orientation: Orientation,
    /// In the stored orientation, like the raster.
    pub gain_map: Option<GainMap>,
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
    let prepared = source.resolved.conversion().prepare(raster.samples.kind());
    let mut pixels = vec![f16::ZERO; width * height * CHANNELS_OUT];
    let rows_per_band = height.div_ceil(bands(width * height));
    let peaks: Vec<Result<f32, DecodeError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = pixels
            .chunks_mut(rows_per_band * width * CHANNELS_OUT)
            .enumerate()
            .map(|(band, output)| {
                let prepared = &prepared;
                scope.spawn(move || convert_band(raster, prepared, band * rows_per_band, output))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or(Err(DecodeError::Layout("a conversion thread panicked")))
            })
            .collect()
    });
    let mut peak = 0.0_f32;
    for band_peak in peaks {
        peak = peak.max(band_peak?);
    }
    let (pixels, width, height) = orient(pixels, raster.width, raster.height, source.orientation);
    let working = DecodedImage::working_description(content_peak(peak))?;
    let gain_map = source
        .gain_map
        .map(|map| orient_gain_map(&map, source.orientation))
        .transpose()?;
    Ok(DecodedImage::new(
        width,
        height,
        pixels,
        source.encoding,
        working,
        gain_map,
    )?)
}

/// The gain map follows the image it applies to.
fn orient_gain_map(map: &GainMap, orientation: Orientation) -> Result<GainMap, DecodeError> {
    let (samples, width, height) = orient_samples(
        map.samples().to_vec(),
        map.width(),
        map.height(),
        orientation,
        usize::from(map.channels()),
    );
    Ok(GainMap::new(
        width,
        height,
        map.channels(),
        samples,
        map.metadata().clone(),
        map.application_primaries(),
    )?)
}

/// Images below this many pixels convert on the calling thread: spawning costs more than it saves.
const PARALLEL_MIN_PIXELS: usize = 1 << 18;
/// At most this many bands, whatever the core count.
const MAX_BANDS: usize = 16;

fn bands(pixels: usize) -> usize {
    if pixels < PARALLEL_MIN_PIXELS {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_BANDS))
}

/// Converts the rows from `first_row` that fill `output`, and returns their peak.
fn convert_band(
    raster: &Raster,
    prepared: &Prepared<'_>,
    first_row: usize,
    output: &mut [f16],
) -> Result<f32, DecodeError> {
    let width = raster.width as usize;
    let channels = raster.channels;
    let mut rgb = vec![0.0_f32; width * 3];
    let mut peak = 0.0_f32;
    for (offset, output_row) in output.chunks_exact_mut(width * CHANNELS_OUT).enumerate() {
        let start = (first_row + offset) * width * channels;
        prepared.convert_row(
            raster.samples.row(start..start + width * channels),
            channels,
            &mut rgb,
        )?;
        for (x, (pixel, colour)) in output_row
            .chunks_exact_mut(CHANNELS_OUT)
            .zip(rgb.chunks_exact(3))
            .enumerate()
        {
            let alpha = if channels.is_multiple_of(2) {
                raster.samples.get(start + x * channels + channels - 1)
            } else {
                1.0
            };
            for (channel, value) in pixel.iter_mut().zip([colour[0], colour[1], colour[2], alpha]) {
                let value = if value.is_nan() {
                    0.0
                } else {
                    value.clamp(-F16_MAX, F16_MAX)
                };
                *channel = f16::from_f32(value);
            }
            peak = peak.max(sanitised_max(colour));
        }
    }
    Ok(peak)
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
    orient_samples(pixels, width, height, orientation, CHANNELS_OUT)
}

/// Applies an EXIF orientation to interleaved samples of `channels` channels.
fn orient_samples(
    pixels: Vec<f16>,
    width: u32,
    height: u32,
    orientation: Orientation,
    channels: usize,
) -> (Vec<f16>, u32, u32) {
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
            let from = (y * w + x) * channels;
            let to = (dy * out_width + dx) * channels;
            out[to..to + channels].copy_from_slice(&pixels[from..from + channels]);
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
    use atlas_color_core::primaries::Primaries;
    use decoded_image::{GainMap, GainMapChannel, GainMapMetadata, f16};
    use image::metadata::Orientation;

    use super::{content_peak, orient_gain_map};

    #[test]
    fn a_gain_map_turns_with_its_image() -> Result<(), Box<dyn std::error::Error>> {
        let channel = GainMapChannel::new(0.0, 1.0, 1.0, 0.0, 0.0)?;
        let metadata = GainMapMetadata::new(0.0, 1.0, true, vec![channel])?;
        let samples = [0.25, 0.75].map(f16::from_f32).to_vec();
        let map = GainMap::new(2, 1, 1, samples, metadata, Primaries::Srgb)?;
        let turned = orient_gain_map(&map, Orientation::Rotate90)?;
        assert_eq!((turned.width(), turned.height()), (1, 2));
        assert_eq!(turned.samples(), map.samples());
        let flipped = orient_gain_map(&map, Orientation::FlipHorizontal)?;
        assert_eq!(flipped.samples()[0], map.samples()[1]);
        Ok(())
    }

    #[test]
    fn rounding_above_white_is_not_hdr() {
        // Regression: ICC-converted SDR photos peaked at 1.0006 and were described as HDR.
        assert!((content_peak(1.000_6) - 1.0).abs() < f32::EPSILON);
        assert!((content_peak(0.4) - 1.0).abs() < f32::EPSILON);
        assert!((content_peak(1.01) - 1.01).abs() < f32::EPSILON);
    }
}
