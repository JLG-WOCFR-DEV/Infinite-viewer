//! The header probe (lot B1): for every fixture of the repository that decodes, the probe reads the same number of
//! pixels without decoding, and the cost it estimates orders the formats as the measured peaks do.

use std::error::Error;
use std::io::Cursor;
use std::path::Path;

use base64::Engine as _;
use image::ImageFormat;
use media_decode::{Format, Limits, Probe, decode_working_named, probe};

type TestResult = Result<(), Box<dyn Error>>;

const GIB: u64 = 1024 * 1024 * 1024;
/// A 100 MP image, as the decode bench generates it.
const HUNDRED_MP: (u32, u32) = (12_000, 8_334);

const fn of(format: Format, bits_per_sample: Option<u8>) -> Probe {
    Probe {
        format,
        width: HUNDRED_MP.0,
        height: HUNDRED_MP.1,
        bits_per_sample,
    }
}

#[test]
fn every_fixture_that_decodes_is_probed_with_the_same_pixel_count() -> TestResult {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut probed = Vec::new();
    for entry in std::fs::read_dir(fixtures)? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".b64"))
        else {
            continue;
        };
        let encoded: String = std::fs::read_to_string(&path)?.split_whitespace().collect();
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
        let extension = Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str());
        let Ok(image) = decode_working_named(&bytes, extension, Limits::default()) else {
            continue;
        };
        let header = probe(&bytes, extension, Limits::default())
            .map_err(|error| format!("{name}: decodes but cannot be probed: {error}"))?;
        // An orientation may swap the sides: the pixel count is what the cost depends on.
        assert_eq!(
            header.pixels(),
            u64::from(image.width()) * u64::from(image.height()),
            "{name}: probed {} × {}, decoded {} × {}",
            header.width,
            header.height,
            image.width(),
            image.height()
        );
        assert!(
            header.estimated_peak_bytes() >= header.pixels() * 8,
            "{name}: at least the f16 copy"
        );
        probed.push(name.to_owned());
    }
    // Every family of the fixtures is covered, not just a few files. PNG has no fixture here: see the next test.
    for extension in [
        ".jpg", ".avif", ".heic", ".jxl", ".exr", ".jp2", ".j2k", ".psd", ".tif", ".dng", ".svgz",
    ] {
        assert!(
            probed.iter().any(|name| name.ends_with(extension)),
            "no {extension} fixture was probed: {probed:?}"
        );
    }
    Ok(())
}

/// A PNG's cost depends on its depth, which its header gives.
#[test]
fn a_png_is_probed_with_its_bit_depth() -> TestResult {
    for (sixteen, bits, per_pixel) in [(false, 8, 23), (true, 16, 36)] {
        let mut bytes = Vec::new();
        let image = if sixteen {
            image::DynamicImage::ImageRgb16(image::ImageBuffer::new(5, 3))
        } else {
            image::DynamicImage::ImageRgb8(image::ImageBuffer::new(5, 3))
        };
        image.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
        let header = probe(&bytes, None, Limits::default())?;
        assert_eq!(header.format, Format::Png);
        assert_eq!((header.width, header.height), (5, 3));
        assert_eq!(header.bits_per_sample, Some(bits));
        assert_eq!(header.peak_bytes_per_pixel(), per_pixel);
        assert_eq!(header.estimated_peak_bytes(), 15 * per_pixel);
    }
    Ok(())
}

#[test]
fn a_file_that_cannot_be_decoded_cannot_be_probed_either() {
    assert!(probe(b"not an image", Some("png"), Limits::default()).is_err());
    assert!(probe(&[], None, Limits::default()).is_err());
}

#[test]
fn a_file_over_the_pixel_limit_is_refused_by_the_probe_as_by_the_decode() -> TestResult {
    let encoded: String = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/photoshop-rle-32x32.psd.b64"),
    )?
    .split_whitespace()
    .collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    assert!(probe(&bytes, Some("psd"), Limits::default()).is_ok());
    assert!(probe(&bytes, Some("psd"), Limits { max_pixels: 1023 }).is_err());
    Ok(())
}

/// The estimates against the peaks measured in phase 2 at 100 MP: never below the measure, and within a tenth
/// above it.
#[test]
fn the_estimate_covers_the_measured_peak_without_much_more() {
    let measured_gib = [
        (of(Format::Png, Some(8)), 2.04),
        (of(Format::Png, Some(16)), 3.17),
        (of(Format::Image(ImageFormat::Tiff), None), 4.10),
        (of(Format::Image(ImageFormat::Jpeg), None), 1.85),
        (of(Format::Image(ImageFormat::WebP), None), 2.26),
        (of(Format::OpenExr, None), 3.50),
        (of(Format::Avif, None), 2.39),
        (of(Format::JpegXl, None), 5.05),
        (of(Format::Heif, None), 2.29),
        (of(Format::Jpeg2000, Some(16)), 4.65),
    ];
    for (probe, measured) in measured_gib {
        #[allow(clippy::cast_precision_loss, reason = "a few GiB, far inside f64")]
        let estimate = probe.estimated_peak_bytes() as f64 / GIB as f64;
        assert!(
            estimate >= measured && estimate <= measured * 1.12,
            "{:?}: estimated {estimate:.2} GiB for a measured {measured} GiB",
            probe.format
        );
    }
}

/// What the default budget of 6 GiB does with two 100 MP images: the heavy formats wait for one another, the light
/// ones still decode together.
#[test]
fn two_hundred_megapixel_images_of_a_heavy_format_do_not_fit_in_six_gibibytes() {
    let budget = 6 * GIB;
    for heavy in [
        of(Format::Png, Some(16)),
        of(Format::Image(ImageFormat::Tiff), None),
        of(Format::OpenExr, None),
        of(Format::JpegXl, None),
        of(Format::Jpeg2000, Some(8)),
    ] {
        assert!(heavy.estimated_peak_bytes() * 2 > budget, "{:?}", heavy.format);
        assert!(
            heavy.estimated_peak_bytes() <= budget,
            "{:?} alone fits",
            heavy.format
        );
    }
    for light in [
        of(Format::Image(ImageFormat::Jpeg), None),
        of(Format::Png, Some(8)),
        of(Format::Avif, None),
        of(Format::Heif, None),
    ] {
        assert!(light.estimated_peak_bytes() * 2 <= budget, "{:?}", light.format);
    }
}
