//! The `ImageIO` float path keeps 10-bit HEIC precision and HDR highlights, with SDR white at 1.0 = 203 cd/m².
//!
//! The fixtures are the P2.0 charts (`v2-decode-conformance fixtures`) re-encoded by `sips` as 10-bit HEIC; their
//! expected values are the chart's working-space values. HEVC is lossy, so tolerances are a few percent.
#![cfg(target_os = "macos")]

use std::collections::BTreeSet;
use std::error::Error;

use atlas_platform_image_codec::{AppleFloatError, DecodedAppleFloat, decode_apple_float};
use base64::Engine as _;
use half::f16;

type TestResult = Result<(), Box<dyn Error>>;

fn decode(encoded: &str) -> Result<DecodedAppleFloat, Box<dyn Error>> {
    let bytes =
        base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())?;
    Ok(decode_apple_float(&bytes, u64::MAX)?)
}

/// RGBA at the centre of chart patch `index` (two rows of sixteen 16 px patches).
fn patch(image: &DecodedAppleFloat, index: usize) -> [f32; 4] {
    let (x, y) = ((index % 16) * 16 + 8, (index / 16) * 16 + 8);
    let start = (y * image.width as usize + x) * 4;
    std::array::from_fn(|c| f16::from_bits(image.rgba_f16[start + c]).to_f32())
}

fn close(actual: f32, expected: f32, relative: f32) -> bool {
    (actual - expected).abs() <= relative * expected.abs().max(0.05)
}

#[test]
fn ten_bit_srgb_heic_lands_in_linear_rec2020_beyond_eight_bits() -> TestResult {
    let image = decode(include_str!(
        "../../../tests/fixtures/macos-imageio-srgb-10bit-256x48.heic.b64"
    ))?;
    assert_eq!((image.width, image.height), (256, 48));
    assert_eq!(image.source_bits, Some(10));
    assert!(!image.itur_2100_transfer);
    assert!(image.icc_profile.is_some());
    // Grey 0.18, white, and sRGB red in Rec.2020: ColorSync converted, nothing clipped.
    for (index, expected) in [(8, [0.18; 3]), (15, [1.0; 3]), (16, [0.6274, 0.0691, 0.0164])] {
        let actual = patch(&image, index);
        for (a, e) in actual.iter().zip(expected) {
            assert!(close(*a, e, 0.03), "patch {index}: {actual:?} vs {expected:?}");
        }
        assert!((actual[3] - 1.0).abs() < 1e-3);
    }
    // The gradient strip (rows 32 to 48) spans 14 levels at 8 bits; the 10-bit source keeps more.
    let row = 40 * image.width as usize * 4;
    let levels: BTreeSet<u16> = (0..image.width as usize)
        .map(|x| image.rgba_f16[row + x * 4 + 1])
        .collect();
    assert!(levels.len() > 20, "{} levels", levels.len());
    Ok(())
}

#[test]
fn pq_and_hlg_heic_keep_highlights_with_white_at_one() -> TestResult {
    // Chart patches 7 and 15: reference white, then the chart's peak (40× for PQ, 4.9× for HLG).
    for (encoded, peak) in [
        (
            include_str!("../../../tests/fixtures/macos-imageio-pq-10bit-256x48.heic.b64"),
            40.0,
        ),
        (
            include_str!("../../../tests/fixtures/macos-imageio-hlg-10bit-256x48.heic.b64"),
            4.9,
        ),
    ] {
        let image = decode(encoded)?;
        assert!(image.itur_2100_transfer);
        assert_eq!(image.source_bits, Some(10));
        let white = patch(&image, 7);
        assert!(close(white[1], 1.0, 0.02), "white {white:?}");
        let brightest = patch(&image, 15);
        assert!(close(brightest[1], peak, 0.03), "peak {brightest:?} vs {peak}");
    }
    Ok(())
}

#[test]
fn eight_bit_heic_and_invalid_sources() -> TestResult {
    let image = decode(include_str!(
        "../../../tests/fixtures/macos-imageio-tiny.heic.b64"
    ))?;
    assert!(image.width > 0 && image.height > 0);
    assert_eq!(
        image.rgba_f16.len(),
        image.width as usize * image.height as usize * 4
    );
    // ImageIO opens a source over arbitrary bytes and finds no image in it.
    assert!(matches!(
        decode_apple_float(b"not an image", u64::MAX),
        Err(AppleFloatError::InvalidSource | AppleFloatError::NoImage)
    ));
    let bytes = base64::engine::general_purpose::STANDARD.decode(
        include_str!("../../../tests/fixtures/macos-imageio-srgb-10bit-256x48.heic.b64")
            .split_whitespace()
            .collect::<String>(),
    )?;
    assert_eq!(
        decode_apple_float(&bytes, 1_000),
        Err(AppleFloatError::PixelLimitExceeded)
    );
    Ok(())
}

/// `decode_apple_float_samples` returns what `ImageIO` decoded, before colour matching: an `OpenEXR` luminance and
/// chroma chart (`media-decode`'s fixture) keeps its own values, and an integer decode is not read as float.
#[test]
fn float_samples_are_returned_before_colour_matching() -> TestResult {
    use atlas_platform_image_codec::decode_apple_float_samples;
    let exr = base64::engine::general_purpose::STANDARD.decode(
        include_str!("../../../tests/fixtures/openexr-yc-rec709-64x32.exr.b64")
            .split_whitespace()
            .collect::<String>(),
    )?;
    let samples = decode_apple_float_samples(&exr, u64::MAX)?;
    assert_eq!((samples.width, samples.height, samples.channels), (64, 32, 3));
    assert_eq!(samples.samples.len(), 64 * 32 * 3);
    // The HDR patch at (24, 24), as `OpenEXR` itself reads it back.
    let start = (24 * 64 + 24) * 3;
    let hdr = &samples.samples[start..start + 3];
    assert!(
        close(hdr[0], 3.990, 1e-3) && close(hdr[2], 3.104, 1e-3),
        "{hdr:?}"
    );
    let heic = base64::engine::general_purpose::STANDARD.decode(
        include_str!("../../../tests/fixtures/macos-imageio-srgb-10bit-256x48.heic.b64")
            .split_whitespace()
            .collect::<String>(),
    )?;
    assert_eq!(
        decode_apple_float_samples(&heic, u64::MAX),
        Err(AppleFloatError::UnsupportedLayout)
    );
    Ok(())
}

/// Regression: `Owned::new` released the NULL that `ImageIO` returns for an image without a gain map, which aborts
/// the process.
#[test]
fn an_image_without_a_gain_map_has_none() -> TestResult {
    use atlas_platform_image_codec::apple_gain_map;
    let heic = base64::engine::general_purpose::STANDARD.decode(
        include_str!("../../../tests/fixtures/macos-imageio-srgb-10bit-256x48.heic.b64")
            .split_whitespace()
            .collect::<String>(),
    )?;
    assert_eq!(apple_gain_map(&heic, u64::MAX), None);
    assert_eq!(apple_gain_map(b"not an image", u64::MAX), None);
    Ok(())
}

#[test]
fn a_gain_map_comes_with_its_metadata_and_applies() -> TestResult {
    use atlas_platform_image_codec::{AppleGainMapKind, apple_gain_map, decode_apple_float_hdr};
    let heic = base64::engine::general_purpose::STANDARD.decode(
        include_str!("../../../tests/fixtures/imageio-apple-gainmap-192x256.heic.b64")
            .split_whitespace()
            .collect::<String>(),
    )?;
    let map = apple_gain_map(&heic, u64::MAX).ok_or("no gain map")?;
    assert_eq!(map.kind, AppleGainMapKind::Apple);
    assert_eq!((map.width, map.height, map.pixel_format), (192, 256, 0x4c30_3038));
    assert_eq!(map.data.len(), map.bytes_per_row * 256);
    assert!(String::from_utf8(map.xmp)?.contains("HDRGainMap:HDRGainMapHeadroom"));
    assert_eq!(apple_gain_map(&heic, 100), None, "over the pixel limit");
    let peak = |image: &DecodedAppleFloat| {
        image
            .rgba_f16
            .iter()
            .map(|value| f16::from_bits(*value).to_f32())
            .fold(0.0_f32, f32::max)
    };
    let sdr = decode_apple_float(&heic, u64::MAX)?;
    let hdr = decode_apple_float_hdr(&heic, u64::MAX)?;
    assert!(peak(&sdr) < 1.5, "{}", peak(&sdr));
    assert!(peak(&hdr) > 2.0, "{}", peak(&hdr));
    Ok(())
}
