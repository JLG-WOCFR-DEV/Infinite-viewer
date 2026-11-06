//! Area-average reduction. Pixels are linear light, so averaging them is physically right, and it runs on values
//! premultiplied by alpha, so that a transparent pixel lends no colour to its neighbours.

use std::ops::Range;

use decoded_image::{DecodedImage, GainMap, SourceEncoding, f16};

use crate::CacheError;

const CHANNELS: usize = 4;
/// Largest finite f16.
const F16_MAX: f32 = 65_504.0;

/// The size of a preview at most `max_edge` on a side. An image that fits keeps its size: nothing is enlarged.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the result is positive and below the source's edge"
)]
pub fn preview_size(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_edge {
        return (width, height);
    }
    let scale = f64::from(max_edge) / f64::from(longest);
    let side = |edge: u32| ((f64::from(edge) * scale).round() as u32).clamp(1, max_edge);
    (side(width), side(height))
}

/// `image` reduced to at most `max_edge`, with its description and its gain map.
///
/// The gain map never exceeds the preview's size. The preview keeps the source's headroom, so that it promises what
/// the full image holds.
///
/// # Errors
///
/// Returns a [`CacheError`] when the result breaks the decoding contract.
pub fn preview(image: &DecodedImage, max_edge: u32) -> Result<DecodedImage, CacheError> {
    let (width, height) = preview_size(image.width(), image.height(), max_edge);
    let pixels = resize(
        image.pixels(),
        (image.width(), image.height()),
        (width, height),
        CHANNELS,
    );
    let gain_map = image
        .gain_map()
        .map(|map| {
            let (map_width, map_height) = preview_size(map.width(), map.height(), width.max(height));
            let samples = resize(
                map.samples(),
                (map.width(), map.height()),
                (map_width, map_height),
                usize::from(map.channels()),
            );
            GainMap::new(
                map_width,
                map_height,
                map.channels(),
                samples,
                map.metadata().clone(),
                map.application_primaries(),
            )
        })
        .transpose()?;
    let source = image.source();
    let encoding = SourceEncoding::new(
        source.codec().to_owned(),
        source.bits_per_sample(),
        source.float_samples(),
        *source.signal(),
        source.content_peak_nits(),
    )?;
    Ok(DecodedImage::new(
        width,
        height,
        pixels,
        encoding,
        *image.working(),
        gain_map,
    )?)
}

/// The source samples one output sample covers, with their weights.
struct Span {
    first: usize,
    weights: Vec<f32>,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "edges are far below 2^24, and the bounds are non-negative"
)]
fn spans(from: usize, to: usize) -> Vec<Span> {
    let scale = from as f64 / to as f64;
    (0..to)
        .map(|index| {
            let (start, end) = (index as f64 * scale, (index + 1) as f64 * scale);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(from);
            let weights = (first..last)
                .map(|source| {
                    let overlap = (end.min((source + 1) as f64) - start.max(source as f64)).max(0.0);
                    (overlap / scale) as f32
                })
                .collect();
            Span { first, weights }
        })
        .collect()
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().min(16))
}

/// Runs `fill` on bands of `out`, each `line` long, passing the band's first line.
fn in_bands<T: Send>(out: &mut [T], line: usize, fill: impl Fn(usize, &mut [T]) + Sync) {
    let lines = out.len() / line;
    let per_band = lines.div_ceil(threads()).max(1);
    std::thread::scope(|scope| {
        for (band, chunk) in out.chunks_mut(per_band * line).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(band * per_band, chunk));
        }
    });
}

/// Reduces interleaved samples. With four channels, the last is alpha.
fn resize(samples: &[f16], from: (u32, u32), to: (u32, u32), channels: usize) -> Vec<f16> {
    if from == to {
        return samples.to_vec();
    }
    let (from_width, from_height) = (from.0 as usize, from.1 as usize);
    let (to_width, to_height) = (to.0 as usize, to.1 as usize);
    let alpha = channels == CHANNELS;
    let horizontal = spans(from_width, to_width);
    let mut rows = vec![0.0_f32; to_width * from_height * channels];
    in_bands(&mut rows, to_width * channels, |first, band| {
        for (offset, line) in band.chunks_exact_mut(to_width * channels).enumerate() {
            let source = &samples[(first + offset) * from_width * channels..][..from_width * channels];
            for (out, span) in line.chunks_exact_mut(channels).zip(&horizontal) {
                for (index, weight) in span.weights.iter().enumerate() {
                    let pixel = &source[(span.first + index) * channels..][..channels];
                    let coverage = if alpha { pixel[channels - 1].to_f32() } else { 1.0 };
                    for (channel, value) in pixel.iter().enumerate() {
                        let premultiplied = alpha && channel < channels - 1;
                        let sample = value.to_f32() * if premultiplied { coverage } else { 1.0 };
                        out[channel] += sample * weight;
                    }
                }
            }
        }
    });
    let vertical = spans(from_height, to_height);
    let mut out = vec![f16::ZERO; to_width * to_height * channels];
    in_bands(&mut out, to_width * channels, |first, band| {
        let mut accumulated = vec![0.0_f32; to_width * channels];
        for (offset, line) in band.chunks_exact_mut(to_width * channels).enumerate() {
            accumulated.fill(0.0);
            let span = &vertical[first + offset];
            for (index, weight) in span.weights.iter().enumerate() {
                let row: Range<usize> = (span.first + index) * to_width * channels
                    ..(span.first + index + 1) * to_width * channels;
                for (sum, value) in accumulated.iter_mut().zip(&rows[row]) {
                    *sum += value * weight;
                }
            }
            for (pixel, values) in line
                .chunks_exact_mut(channels)
                .zip(accumulated.chunks_exact(channels))
            {
                let coverage = if alpha { values[channels - 1] } else { 1.0 };
                for (channel, (sample, value)) in pixel.iter_mut().zip(values).enumerate() {
                    let colour = alpha && channel < channels - 1;
                    let straight = match (colour, coverage > 0.0) {
                        (true, true) => value / coverage,
                        (true, false) => 0.0,
                        (false, _) => *value,
                    };
                    *sample = f16::from_f32(straight.clamp(-F16_MAX, F16_MAX));
                }
            }
        }
    });
    if !alpha {
        // Rounding must not push an encoded gain sample out of [0, 1]: the contract refuses it.
        for sample in &mut out {
            *sample = f16::from_f32(sample.to_f32().clamp(0.0, 1.0));
        }
    }
    out
}

#[cfg(test)]
mod tests;
