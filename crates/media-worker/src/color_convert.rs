//! Convert an RGB JPEG through its embedded ICC profile into sRGB.
//!
//! The worker uses the profile bytes, not the profile name, with a relative colorimetric
//! intent. A missing profile keeps the decoded samples under the existing sRGB assumption.
//! An invalid, gray, or otherwise incompatible profile also keeps those samples and reports
//! why. This path is only for 8-bit RGB JPEG. It does not qualify CMYK, HDR, or RAW.

use image::DynamicImage;
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, TransformOptions};

const MAX_JPEG_MARKERS: usize = 256;
const ICC_HEADER: &[u8] = b"ICC_PROFILE\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpegProfileDisposition {
    NoProfile,
    Converted,
    KeptDecoded(&'static str),
}

#[must_use]
pub fn apply_jpeg_profile_to_srgb(image: DynamicImage, jpeg_prefix: &[u8]) -> DynamicImage {
    let (image, disposition) = convert_jpeg_rgb_profile(image, jpeg_prefix);
    if let JpegProfileDisposition::KeptDecoded(reason) = disposition {
        tracing::warn!("infinite-viewer: JPEG RGB ICC profile left unchanged ({reason})");
    }
    image
}

#[must_use]
pub fn convert_jpeg_rgb_profile(
    image: DynamicImage,
    jpeg_prefix: &[u8],
) -> (DynamicImage, JpegProfileDisposition) {
    let Some(profile_bytes) = extract_jpeg_icc(jpeg_prefix) else {
        return (image, JpegProfileDisposition::NoProfile);
    };
    convert_rgb_profile(image, &profile_bytes)
}

/// Converts an RGB raster through a real embedded ICC profile while preserving alpha.
#[must_use]
pub fn convert_rgb_profile(
    image: DynamicImage,
    profile_bytes: &[u8],
) -> (DynamicImage, JpegProfileDisposition) {
    let Ok(profile) = ColorProfile::new_from_slice(profile_bytes) else {
        return (image, JpegProfileDisposition::KeptDecoded("invalid ICC profile"));
    };
    if profile.color_space == DataColorSpace::Gray {
        return (
            image,
            JpegProfileDisposition::KeptDecoded("gray ICC profile is not applied to RGB samples"),
        );
    }
    if profile.color_space != DataColorSpace::Rgb {
        return (
            image,
            JpegProfileDisposition::KeptDecoded("ICC profile is not an RGB color space"),
        );
    }
    let destination = ColorProfile::new_srgb();
    let options = TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        ..TransformOptions::default()
    };
    let Ok(transform) = profile.create_transform_8bit(Layout::Rgba, &destination, Layout::Rgba, options)
    else {
        return (
            image,
            JpegProfileDisposition::KeptDecoded("ICC profile cannot be transformed to sRGB"),
        );
    };
    let mut rgba = image.into_rgba8();
    let mut converted = vec![0_u8; rgba.as_raw().len()];
    if transform.transform(rgba.as_raw(), &mut converted).is_err() {
        return (
            DynamicImage::ImageRgba8(rgba),
            JpegProfileDisposition::KeptDecoded("ICC transform failed"),
        );
    }
    for (pixel, sample) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(converted.as_chunks::<4>().0.iter())
    {
        pixel[0] = sample[0];
        pixel[1] = sample[1];
        pixel[2] = sample[2];
    }
    (DynamicImage::ImageRgba8(rgba), JpegProfileDisposition::Converted)
}

#[must_use]
pub fn extract_jpeg_icc(jpeg: &[u8]) -> Option<Vec<u8>> {
    if jpeg.get(..2)? != b"\xff\xd8" {
        return None;
    }
    let mut cursor = 2_usize;
    let mut chunks: Vec<(u8, Vec<u8>)> = Vec::new();
    for _ in 0..MAX_JPEG_MARKERS {
        while jpeg_byte(jpeg, cursor)? != 0xff {
            cursor = cursor.checked_add(1)?;
        }
        while jpeg_byte(jpeg, cursor)? == 0xff {
            cursor = cursor.checked_add(1)?;
        }
        let marker = jpeg_byte(jpeg, cursor)?;
        cursor = cursor.checked_add(1)?;
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([
            jpeg_byte(jpeg, cursor)?,
            jpeg_byte(jpeg, cursor.checked_add(1)?)?,
        ]));
        if length < 2 {
            return None;
        }
        let payload = cursor.checked_add(2)?;
        let end = cursor.checked_add(length)?;
        if end > jpeg.len() {
            return None;
        }
        if marker == 0xe2 {
            let data = jpeg.get(payload..end)?;
            if let Some(rest) = data.strip_prefix(ICC_HEADER) {
                let sequence = *rest.first()?;
                let chunk = rest.get(2..)?.to_vec();
                chunks.push((sequence, chunk));
            }
        }
        cursor = end;
    }
    if chunks.is_empty() {
        return None;
    }
    chunks.sort_by_key(|(sequence, _)| *sequence);
    let mut profile = Vec::new();
    for (_, chunk) in chunks {
        profile.extend_from_slice(&chunk);
    }
    Some(profile)
}

fn jpeg_byte(jpeg: &[u8], index: usize) -> Option<u8> {
    jpeg.get(index).copied()
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, RgbaImage};
    use moxcms::ColorProfile;

    use super::{
        ICC_HEADER, JpegProfileDisposition, apply_jpeg_profile_to_srgb, convert_jpeg_rgb_profile,
        extract_jpeg_icc,
    };

    /// Collects what the worker would write to stderr.
    #[derive(Clone, Default)]
    struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| std::io::Error::other("poisoned"))?
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_kept_profile_prints_the_same_stderr_line_as_before_tracing() -> Result<(), String> {
        use tracing_subscriber::prelude::*;

        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::registry().with(crate::stderr_layer(move || writer.clone()));
        tracing::subscriber::with_default(subscriber, || {
            // A dependency event must not reach the shell's diagnostic line.
            tracing::warn!(target: "jxl_oxide", "not a worker diagnostic");
            apply_jpeg_profile_to_srgb(orange(200), &jpeg_with_icc(&[0, 1, 2, 3, 4]))
        });
        let text = String::from_utf8(captured.0.lock().map_err(|_| "poisoned")?.clone())
            .map_err(|error| error.to_string())?;
        assert_eq!(
            text,
            "infinite-viewer: JPEG RGB ICC profile left unchanged (invalid ICC profile)\n"
        );
        Ok(())
    }

    fn jpeg_with_icc(profile: &[u8]) -> Vec<u8> {
        jpeg_with_icc_chunks(&[(1, profile)])
    }

    fn jpeg_with_icc_chunks(chunks: &[(u8, &[u8])]) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8];
        let count = u8::try_from(chunks.len()).unwrap_or(u8::MAX);
        for (sequence, chunk) in chunks {
            jpeg.extend_from_slice(&[0xff, 0xe2]);
            let payload = [ICC_HEADER, &[*sequence, count], *chunk].concat();
            let length = u16::try_from(payload.len() + 2).unwrap_or(u16::MAX);
            jpeg.extend_from_slice(&length.to_be_bytes());
            jpeg.extend_from_slice(&payload);
        }
        jpeg.extend_from_slice(&[0xff, 0xda, 0x00, 0x02]);
        jpeg
    }

    fn orange(alpha: u8) -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, image::Rgba([200, 80, 20, alpha])))
    }

    fn pixel_of(image: &DynamicImage) -> [u8; 4] {
        let rgba = image.to_rgba8();
        let pixel = rgba.get_pixel(0, 0);
        [pixel[0], pixel[1], pixel[2], pixel[3]]
    }

    fn assert_near(actual: [u8; 4], expected: [u8; 4], tolerance: u8) {
        for (index, (left, right)) in actual.iter().zip(expected).enumerate() {
            let delta = left.abs_diff(right);
            assert!(
                delta <= tolerance,
                "channel {index}: {left} vs {right} differs by {delta}"
            );
        }
    }

    fn srgb_to_linear(channel: f64) -> f64 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn linear_to_srgb_u8(channel: f64) -> u8 {
        let encoded = if channel <= 0.003_130_8 {
            channel * 12.92
        } else {
            1.055f64.mul_add(channel.clamp(0.0, 1.0).powf(1.0 / 2.4), -0.055)
        };
        let scaled = (encoded.clamp(0.0, 1.0) * 255.0).round();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled is clamped to 0..=255 before the integer conversion"
        )]
        {
            scaled as u8
        }
    }

    fn dot(rgb: [f64; 3], row: [f64; 3]) -> f64 {
        rgb[2].mul_add(row[2], rgb[1].mul_add(row[1], rgb[0] * row[0]))
    }

    fn map_linear(rgb: [f64; 3], matrix: [[f64; 3]; 3]) -> [f64; 3] {
        [dot(rgb, matrix[0]), dot(rgb, matrix[1]), dot(rgb, matrix[2])]
    }

    /// CSS Color 4 linear Display P3 to linear sRGB. Independent of the ICC engine.
    fn reference_display_p3(pixel: [u8; 4]) -> [u8; 4] {
        let linear = [
            srgb_to_linear(f64::from(pixel[0]) / 255.0),
            srgb_to_linear(f64::from(pixel[1]) / 255.0),
            srgb_to_linear(f64::from(pixel[2]) / 255.0),
        ];
        let mapped = map_linear(
            linear,
            [
                [1.224_940_176_3, -0.224_940_176_3, 0.0],
                [-0.042_056_954_6, 1.042_056_954_6, 0.0],
                [-0.019_637_554_6, -0.078_636_036_9, 1.098_273_591_5],
            ],
        );
        [
            linear_to_srgb_u8(mapped[0]),
            linear_to_srgb_u8(mapped[1]),
            linear_to_srgb_u8(mapped[2]),
            pixel[3],
        ]
    }

    /// Adobe RGB (1998) gamma 2.19921875 and the published D65 matrices. Independent of the ICC engine.
    fn reference_adobe_rgb(pixel: [u8; 4]) -> [u8; 4] {
        let gamma = 2.199_218_75;
        let linear = [
            (f64::from(pixel[0]) / 255.0).powf(gamma),
            (f64::from(pixel[1]) / 255.0).powf(gamma),
            (f64::from(pixel[2]) / 255.0).powf(gamma),
        ];
        let xyz = map_linear(
            linear,
            [
                [0.576_730_9, 0.185_554_0, 0.188_185_2],
                [0.297_376_9, 0.627_349_1, 0.075_274_1],
                [0.027_034_3, 0.070_687_2, 0.991_108_5],
            ],
        );
        let srgb = map_linear(
            xyz,
            [
                [3.240_454_2, -1.537_138_5, -0.498_531_4],
                [-0.969_266_0, 1.876_010_8, 0.041_556_0],
                [0.055_643_4, -0.204_025_9, 1.057_225_2],
            ],
        );
        [
            linear_to_srgb_u8(srgb[0]),
            linear_to_srgb_u8(srgb[1]),
            linear_to_srgb_u8(srgb[2]),
            pixel[3],
        ]
    }

    fn encoded(profile: &ColorProfile) -> Result<Vec<u8>, String> {
        profile.encode().map_err(|error| error.to_string())
    }

    #[test]
    fn valid_rgb_profiles_match_independent_matrices_and_keep_alpha() -> Result<(), String> {
        let source = [200_u8, 80, 20, 128];
        let image = orange(128);
        let cases = [
            (ColorProfile::new_srgb(), source, false),
            (ColorProfile::new_display_p3(), reference_display_p3(source), true),
            (ColorProfile::new_adobe_rgb(), reference_adobe_rgb(source), true),
        ];
        for (profile, expected, must_change) in cases {
            let (converted, disposition) =
                convert_jpeg_rgb_profile(image.clone(), &jpeg_with_icc(&encoded(&profile)?));
            assert_eq!(disposition, JpegProfileDisposition::Converted);
            let actual = pixel_of(&converted);
            assert_eq!(actual[3], 128);
            assert_near(actual, expected, 2);
            if must_change {
                assert!(
                    actual[..3] != source[..3],
                    "wide-gamut sample did not change: {actual:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn a_name_tag_is_not_a_profile_and_invalid_or_gray_profiles_keep_samples() -> Result<(), String> {
        let image = orange(200);
        let unchanged = [200_u8, 80, 20, 200];
        let (named, named_disposition) =
            convert_jpeg_rgb_profile(image.clone(), &jpeg_with_icc(b"desc Display P3"));
        assert_eq!(pixel_of(&named), unchanged);
        assert_eq!(
            named_disposition,
            JpegProfileDisposition::KeptDecoded("invalid ICC profile")
        );
        let (broken, broken_disposition) =
            convert_jpeg_rgb_profile(image.clone(), &jpeg_with_icc(&[0, 1, 2, 3, 4]));
        assert_eq!(pixel_of(&broken), unchanged);
        assert_eq!(
            broken_disposition,
            JpegProfileDisposition::KeptDecoded("invalid ICC profile")
        );
        let gray = ColorProfile::new_gray_with_gamma(2.2);
        let (gray_image, gray_disposition) =
            convert_jpeg_rgb_profile(image.clone(), &jpeg_with_icc(&encoded(&gray)?));
        assert_eq!(pixel_of(&gray_image), unchanged);
        assert_eq!(
            gray_disposition,
            JpegProfileDisposition::KeptDecoded("gray ICC profile is not applied to RGB samples")
        );
        let (missing, missing_disposition) = convert_jpeg_rgb_profile(image, b"not a jpeg");
        assert_eq!(pixel_of(&missing), unchanged);
        assert_eq!(missing_disposition, JpegProfileDisposition::NoProfile);
        Ok(())
    }

    #[test]
    fn split_app2_chunks_convert_once_and_a_gap_keeps_the_decode() -> Result<(), String> {
        let profile = encoded(&ColorProfile::new_display_p3())?;
        let split = profile.len() / 2;
        let jpeg = jpeg_with_icc_chunks(&[(2, &profile[split..]), (1, &profile[..split])]);
        assert_eq!(extract_jpeg_icc(&jpeg).unwrap_or_default(), profile);
        let (converted, disposition) = convert_jpeg_rgb_profile(orange(255), &jpeg);
        assert_eq!(disposition, JpegProfileDisposition::Converted);
        assert_near(pixel_of(&converted), reference_display_p3([200, 80, 20, 255]), 2);

        let truncated = jpeg_with_icc_chunks(&[(1, &profile[..split])]);
        let (kept, kept_disposition) = convert_jpeg_rgb_profile(orange(255), &truncated);
        assert_eq!(pixel_of(&kept), [200, 80, 20, 255]);
        assert_eq!(
            kept_disposition,
            JpegProfileDisposition::KeptDecoded("invalid ICC profile")
        );
        Ok(())
    }

    #[test]
    fn an_invalid_profile_does_not_block_a_later_valid_conversion() -> Result<(), String> {
        let image = orange(255);
        let (_kept, first) = convert_jpeg_rgb_profile(image.clone(), &jpeg_with_icc(b"not-icc"));
        assert_eq!(first, JpegProfileDisposition::KeptDecoded("invalid ICC profile"));
        let (converted, second) =
            convert_jpeg_rgb_profile(image, &jpeg_with_icc(&encoded(&ColorProfile::new_display_p3())?));
        assert_eq!(second, JpegProfileDisposition::Converted);
        assert_near(pixel_of(&converted), reference_display_p3([200, 80, 20, 255]), 2);
        Ok(())
    }
}
