//! Photos as the methods see them: 8-bit sRGB, from the thumbnail the app decodes.

use half::f16;
use image::{RgbImage, imageops};
use media_decode::{Limits, decode_thumbnail_staged};

use crate::{LabError, Result};

/// Longest edge of the thumbnail every method starts from.
pub const EDGE: u32 = 512;

/// Linear Rec.2020 to linear sRGB (BT.2087, inverted), D65 for both.
const TO_SRGB: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];

/// The photo's thumbnail, at most `edge` pixels on its longest side. The app's decoder may return a larger or a
/// smaller embedded thumbnail; a larger one is reduced here.
///
/// # Errors
///
/// The decoder's refusal.
pub fn thumbnail(bytes: &[u8], extension: Option<&str>, edge: u32) -> Result<RgbImage> {
    let image = decode_thumbnail_staged(bytes, extension, edge, Limits::default())?.finish()?;
    let pixels = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| encode([pixel[0], pixel[1], pixel[2]]))
        .collect();
    let picture = RgbImage::from_raw(image.width(), image.height(), pixels)
        .ok_or_else(|| LabError::Usage("the decoder returned a wrong pixel count".to_owned()))?;
    Ok(fit(picture, edge))
}

fn encode(rec2020: [f16; 3]) -> [u8; 3] {
    let linear = rec2020.map(f16::to_f32);
    TO_SRGB.map(|row| to_byte(row[0].mul_add(linear[0], row[1].mul_add(linear[1], row[2] * linear[2]))))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 before the cast"
)]
fn to_byte(linear: f32) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    let encoded = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055f32.mul_add(linear.powf(1.0 / 2.4), -0.055)
    };
    encoded.mul_add(255.0, 0.5).clamp(0.0, 255.0) as u8
}

fn from_byte(byte: u8) -> f32 {
    let encoded = f32::from(byte) / 255.0;
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Reduces `picture` so that its longest side is at most `edge`.
#[must_use]
pub fn fit(picture: RgbImage, edge: u32) -> RgbImage {
    let longest = picture.width().max(picture.height());
    if longest <= edge {
        return picture;
    }
    let scale = |side: u32| (side * edge / longest).max(1);
    imageops::resize(
        &picture,
        scale(picture.width()),
        scale(picture.height()),
        imageops::FilterType::Triangle,
    )
}

/// The three generated variants of a photo: a crop, an exposure change, and both. `seed` fixes the parameters.
#[must_use]
pub fn variants(picture: &RgbImage, seed: u64) -> [(&'static str, RgbImage); 3] {
    let mut random = crate::metrics::Random::new(seed);
    // A side between 60 % and 85 % of the original, anywhere in it; one stop darker or brighter to one and a half.
    let side = random.unit().mul_add(0.25, 0.60);
    let (x, y) = (random.unit(), random.unit());
    let stops = random.unit().mul_add(0.5, 1.0) * if random.unit() < 0.5 { -1.0 } else { 1.0 };
    let cropped = fit(crop(picture, side, x, y), EDGE);
    let exposed = expose(&fit(picture.clone(), EDGE), stops);
    let both = expose(&cropped, stops);
    [("crop", cropped), ("exposure", exposed), ("crop+exposure", both)]
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sizes and offsets are fractions of a u32 side, between 0 and that side"
)]
fn crop(picture: &RgbImage, side: f64, x: f64, y: f64) -> RgbImage {
    let (width, height) = picture.dimensions();
    let kept = |length: u32| ((f64::from(length) * side) as u32).max(1);
    let offset = |length: u32, at: f64| (f64::from(length - kept(length)) * at) as u32;
    imageops::crop_imm(
        picture,
        offset(width, x),
        offset(height, y),
        kept(width),
        kept(height),
    )
    .to_image()
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a gain between 0.35 and 2.83 loses nothing that matters"
)]
fn expose(picture: &RgbImage, stops: f64) -> RgbImage {
    let gain = stops.exp2() as f32;
    let table: Vec<u8> = (0..=u8::MAX)
        .map(|byte| to_byte(from_byte(byte) * gain))
        .collect();
    let mut out = picture.clone();
    for byte in out.iter_mut() {
        *byte = table[usize::from(*byte)];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{RgbImage, encode, expose, f16, fit, variants};

    #[test]
    fn white_and_srgb_red_survive_the_conversion() {
        assert_eq!(encode([f16::ONE; 3]), [255, 255, 255]);
        // Linear sRGB red in Rec.2020 (first column of BT.2087's matrix).
        assert_eq!(
            encode([0.627_404, 0.069_097, 0.016_391].map(f16::from_f32)),
            [255, 0, 0]
        );
    }

    #[test]
    fn exposure_follows_linear_light_and_clips() {
        let grey = RgbImage::from_pixel(1, 1, image::Rgb([188, 188, 188]));
        // sRGB 188 is half of white: one stop brighter is white, one stop darker a quarter (137).
        assert_eq!(expose(&grey, 1.0).get_pixel(0, 0).0, [255; 3]);
        assert_eq!(expose(&grey, -1.0).get_pixel(0, 0).0, [137; 3]);
    }

    #[test]
    fn variants_are_reproducible_and_a_crop_is_smaller() {
        let picture = RgbImage::from_fn(200, 100, |x, y| {
            image::Rgb([x.to_le_bytes()[0], y.to_le_bytes()[0], 90])
        });
        let first = variants(&picture, 7);
        assert_eq!(first, variants(&picture, 7));
        assert_ne!(first, variants(&picture, 8));
        assert!(first[0].1.width() < 200 && first[1].1.width() == 200);
        assert_eq!(fit(picture, 50).dimensions(), (50, 25));
    }
}
