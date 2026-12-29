//! The classical features: a 64-bit perceptual hash and a colour histogram.

use image::{RgbImage, imageops};

const SIDE: usize = 32;
const KEPT: usize = 8;
const HUES: usize = 16;
const LEVELS: usize = 4;
const BINS: usize = HUES * LEVELS * LEVELS;

/// The features of one photo, or of one generated variant.
#[derive(Debug, Clone, PartialEq)]
pub struct Features {
    pub hash: u64,
    pub histogram: Vec<f32>,
    /// Vision's feature print, where the platform has one.
    pub print: Option<Vec<f32>>,
}

/// pHash: the 8 × 8 lowest frequencies of the DCT of a 32 × 32 luma image, each compared with their median. The
/// constant term, which only holds the mean brightness, does not count in the median.
#[must_use]
pub fn perceptual_hash(picture: &RgbImage) -> u64 {
    let small = imageops::resize(picture, 32, 32, imageops::FilterType::Triangle);
    let luma: Vec<f32> = small
        .pixels()
        .map(|p| {
            0.299f32.mul_add(
                f32::from(p[0]),
                0.587f32.mul_add(f32::from(p[1]), 0.114 * f32::from(p[2])),
            )
        })
        .collect();
    let basis = basis();
    // Rows first, then columns; only the kept frequencies are computed.
    let mut rows = [[0.0f32; KEPT]; SIDE];
    for (row, line) in rows.iter_mut().zip(luma.as_chunks::<SIDE>().0) {
        for (value, wave) in row.iter_mut().zip(&basis) {
            *value = line.iter().zip(wave).map(|(a, b)| a * b).sum();
        }
    }
    let mut kept = [0.0f32; KEPT * KEPT];
    for (index, value) in kept.iter_mut().enumerate() {
        let (v, u) = (index / KEPT, index % KEPT);
        *value = rows.iter().zip(&basis[v]).map(|(row, wave)| row[u] * wave).sum();
    }
    let mut sorted = kept[1..].to_vec();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    kept.iter()
        .enumerate()
        .fold(0, |hash, (bit, value)| hash | (u64::from(*value > median) << bit))
}

#[allow(clippy::cast_precision_loss, reason = "indices below 32")]
fn basis() -> [[f32; SIDE]; KEPT] {
    let mut out = [[0.0; SIDE]; KEPT];
    for (frequency, wave) in out.iter_mut().enumerate() {
        for (x, value) in wave.iter_mut().enumerate() {
            let angle = std::f32::consts::PI / SIDE as f32 * (x as f32 + 0.5) * frequency as f32;
            *value = angle.cos();
        }
    }
    out
}

/// An HSV histogram (16 hues, 4 saturations, 4 values) that sums to 1.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "pixel counts of a thumbnail fit an f32's 24 bits"
)]
pub fn histogram(picture: &RgbImage) -> Vec<f32> {
    let mut counts = vec![0u32; BINS];
    for pixel in picture.pixels() {
        counts[bin(pixel.0)] += 1;
    }
    let total = (picture.width() * picture.height()).max(1) as f32;
    counts.into_iter().map(|count| count as f32 / total).collect()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "hue is in 0..6 and the levels are clamped to 0..LEVELS"
)]
fn bin(rgb: [u8; 3]) -> usize {
    let (top, bottom) = (rgb[0].max(rgb[1]).max(rgb[2]), rgb[0].min(rgb[1]).min(rgb[2]));
    let [r, g, b] = rgb.map(f32::from);
    let (high, chroma) = (f32::from(top), f32::from(top - bottom));
    let hue = if top == bottom {
        0.0
    } else if top == rgb[0] {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if top == rgb[1] {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    let saturation = if top == 0 { 0.0 } else { chroma / high };
    let level = |unit: f32| ((unit * 4.0) as usize).min(LEVELS - 1);
    let hue = ((hue / 6.0 * 16.0) as usize).min(HUES - 1);
    (hue * LEVELS + level(saturation)) * LEVELS + level(high / 255.0)
}

/// Share of the hash bits that differ, 0 to 1.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "at most 64")]
pub fn hash_distance(a: &Features, b: &Features) -> f32 {
    (a.hash ^ b.hash).count_ones() as f32 / 64.0
}

/// One minus the histogram intersection, 0 to 1.
#[must_use]
pub fn histogram_distance(a: &Features, b: &Features) -> f32 {
    1.0 - a
        .histogram
        .iter()
        .zip(&b.histogram)
        .map(|(a, b)| a.min(*b))
        .sum::<f32>()
}

/// Euclidean distance between feature prints, as Vision's `computeDistance`. Infinite when one is missing.
#[must_use]
pub fn print_distance(a: &Features, b: &Features) -> f32 {
    match (&a.print, &b.print) {
        (Some(a), Some(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt(),
        _ => f32::INFINITY,
    }
}

/// `print` as it would read back from one signed byte per value and one `f32` scale.
#[must_use]
pub fn through_int8(print: &[f32]) -> Vec<f32> {
    let largest = print
        .iter()
        .fold(0.0f32, |largest, value| largest.max(value.abs()));
    if largest == 0.0 {
        return print.to_vec();
    }
    let step = largest / 127.0;
    print.iter().map(|value| (value / step).round() * step).collect()
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::{Features, RgbImage, bin, hash_distance, histogram, histogram_distance, perceptual_hash};

    fn features(picture: &RgbImage) -> Features {
        Features {
            hash: perceptual_hash(picture),
            histogram: histogram(picture),
            print: None,
        }
    }

    #[test]
    fn a_hash_ignores_size_and_brightness_and_sees_a_mirror() {
        let shape = |scale: u32, gain: u32| {
            RgbImage::from_fn(64 * scale, 48 * scale, |x, y| {
                let (x, y) = (x / scale, y / scale);
                let value =
                    u8::try_from((x * 2 + if y > 20 && x < 30 { 60 } else { 0 }) * gain / 4).unwrap_or(255);
                Rgb([value; 3])
            })
        };
        let picture = features(&shape(1, 4));
        assert!(hash_distance(&picture, &features(&shape(3, 4))) < 0.05);
        assert!(hash_distance(&picture, &features(&shape(1, 3))) < 0.05);
        let mirrored = image::imageops::flip_horizontal(&shape(1, 4));
        assert!(hash_distance(&picture, &features(&mirrored)) > 0.3);
    }

    #[test]
    fn histograms_compare_colours_only() {
        let half = |a: [u8; 3], b: [u8; 3]| RgbImage::from_fn(4, 4, |x, _| Rgb(if x < 2 { a } else { b }));
        let (red, blue, green) = ([255, 0, 0], [0, 0, 255], [0, 255, 0]);
        let red_blue = features(&half(red, blue));
        assert!(histogram_distance(&red_blue, &features(&half(blue, red))).abs() < 1e-6);
        assert!((histogram_distance(&red_blue, &features(&half(red, green))) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn int8_keeps_each_value_within_half_a_step() {
        let print = [0.5f32, -1.27, 0.004, 0.0];
        let expected = [0.5f32, -1.27, 0.0, 0.0];
        for (value, expected) in super::through_int8(&print).iter().zip(expected) {
            assert!((value - expected).abs() < 1e-6, "{value} {expected}");
        }
        assert_eq!(super::through_int8(&[0.0; 3]), [0.0; 3]);
    }

    #[test]
    fn every_colour_has_a_bin() {
        for rgb in [[0; 3], [255; 3], [255, 0, 1], [1, 2, 3], [0, 255, 255]] {
            assert!(bin(rgb) < super::BINS);
        }
    }
}
