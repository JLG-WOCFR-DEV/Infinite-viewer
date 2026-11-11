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

/// A 100 MP image of `format`; `lean` as [`Probe::lean`].
const fn of(format: Format, bits_per_sample: Option<u8>, lean: bool) -> Probe {
    Probe {
        format,
        width: HUNDRED_MP.0,
        height: HUNDRED_MP.1,
        bits_per_sample,
        lean,
    }
}

fn fixture(name: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(format!("{name}.b64"));
    let encoded: String = std::fs::read_to_string(path)?.split_whitespace().collect();
    Ok(base64::engine::general_purpose::STANDARD.decode(encoded)?)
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

/// A PNG's cost depends on its depth and on whether its rows come in order, which its header gives: an
/// interlaced PNG is decoded whole, and costs what it did before lot B2.
#[test]
fn a_png_is_probed_with_its_bit_depth_and_its_interlacing() -> TestResult {
    for (sixteen, bits, by_rows, whole) in [(false, 8, 15, 23), (true, 16, 22, 36)] {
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
        assert!(header.lean);
        assert_eq!(header.peak_bytes_per_pixel(), by_rows);
        assert_eq!(header.estimated_peak_bytes(), 15 * by_rows);
        // The same header, declared interlaced: the last byte of `IHDR`, before its CRC.
        assert_eq!(&bytes[12..16], b"IHDR");
        bytes[28] = 1;
        let mut crc = flate2::Crc::new();
        crc.update(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&crc.sum().to_be_bytes());
        let interlaced = probe(&bytes, None, Limits::default())?;
        assert!(!interlaced.lean);
        assert_eq!(interlaced.peak_bytes_per_pixel(), whole);
    }
    Ok(())
}

/// A TIFF in plain strips is read band by band and costs less than one decoded whole. The probe tells them apart
/// as the decode does.
#[test]
fn the_probe_says_whether_a_tiff_is_read_by_strips() -> TestResult {
    use tiff::encoder::{TiffEncoder, colortype::RGB8};
    use tiff::tags::Tag;
    let strips = probe(
        &fixture("libtiff-flower-rgb-16-73x43.tif")?,
        None,
        Limits::default(),
    )?;
    assert!(strips.lean);
    assert_eq!(strips.peak_bytes_per_pixel(), 27);
    // Twelve bits a sample are unpacked by this crate's own reader, whole.
    let packed = probe(
        &fixture("tiffcp-flower-rgb-12-lzw-tiled-73x43.tif")?,
        None,
        Limits::default(),
    )?;
    assert!(!packed.lean);
    assert_eq!(packed.peak_bytes_per_pixel(), 47);
    // Strips of a turned image: still read by rows, since lot B2 puts each band in its place.
    let mut turned = Vec::new();
    {
        let mut encoder = TiffEncoder::new(Cursor::new(&mut turned))?;
        let mut image = encoder.new_image::<RGB8>(16, 8)?;
        image.encoder().write_tag(Tag::Orientation, 6_u16)?;
        image.write_data(&[7_u8; 16 * 8 * 3])?;
    }
    let turned = probe(&turned, None, Limits::default())?;
    assert!(turned.lean);
    assert_eq!((turned.width, turned.height), (16, 8));
    Ok(())
}

/// An `OpenEXR` part costs less when its half floats are kept as stored, which alpha rules out.
#[test]
fn the_probe_says_whether_an_openexr_keeps_its_half_floats() -> TestResult {
    use exr::prelude::{Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage};
    let half = half::f16::from_f32(0.5);
    let mut kept = Cursor::new(Vec::new());
    let channels = SpecificChannels::rgb(move |_: Vec2<usize>| (half, half, half));
    Image::from_layer(Layer::new(
        (4, 2),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        channels,
    ))
    .write()
    .to_buffered(&mut kept)?;
    let kept = probe(&kept.into_inner(), None, Limits::default())?;
    assert_eq!(kept.format, Format::OpenExr);
    assert!(kept.lean);
    assert_eq!(kept.peak_bytes_per_pixel(), 21);
    let mut widened = Cursor::new(Vec::new());
    let channels = SpecificChannels::rgba(move |_: Vec2<usize>| (half, half, half, half));
    Image::from_layer(Layer::new(
        (4, 2),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        channels,
    ))
    .write()
    .to_buffered(&mut widened)?;
    let widened = probe(&widened.into_inner(), None, Limits::default())?;
    assert!(!widened.lean);
    assert_eq!(widened.peak_bytes_per_pixel(), 40);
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

/// The estimates against the peaks measured after lot B2, in bytes per pixel, the larger of the 100 MP and the
/// 24 MP measure: never below the measure, and within an eighth above it. The TIFF's margin is wider: the measure
/// is of three float channels, and the factor allows a fourth.
#[test]
fn the_estimate_covers_the_measured_peak_without_much_more() {
    let measured = [
        (of(Format::Png, Some(8), true), 14.1, 1.125),
        (of(Format::Png, Some(16), true), 20.6, 1.125),
        (of(Format::Image(ImageFormat::Tiff), None, true), 20.8, 1.3),
        (of(Format::Image(ImageFormat::Jpeg), None, false), 12.0, 1.125),
        (of(Format::Image(ImageFormat::WebP), None, false), 16.4, 1.125),
        (of(Format::OpenExr, None, true), 19.7, 1.125),
        (of(Format::Psd, Some(8), false), 19.2, 1.125),
        (of(Format::Avif, None, false), 17.8, 1.125),
        (of(Format::JpegXl, None, false), 46.6, 1.125),
        (of(Format::Heif, None, false), 21.1, 1.125),
        (of(Format::Jpeg2000, Some(16), false), 50.0, 1.125),
    ];
    for (probe, bytes_per_pixel, margin) in measured {
        #[allow(clippy::cast_precision_loss, reason = "a few dozen bytes, far inside f64")]
        let estimate = probe.peak_bytes_per_pixel() as f64;
        assert!(
            estimate >= bytes_per_pixel && estimate <= bytes_per_pixel * margin,
            "{:?}: {estimate} bytes per pixel estimated for {bytes_per_pixel} measured",
            probe.format
        );
    }
}

/// What the default budget of 6 GiB does with 100 MP images. Before lot B2 two 16-bit PNGs, TIFFs or `OpenEXR`
/// images waited for one another; read by rows or with their half floats kept, they now decode together, like the
/// light formats. The formats whose codec holds the memory, and the whole-image paths, still wait.
#[test]
fn the_default_budget_decodes_two_lean_images_together_and_heavy_ones_in_turn() {
    let budget = 6 * GIB;
    for heavy in [
        of(Format::JpegXl, None, false),
        of(Format::Jpeg2000, Some(8), false),
        of(Format::Png, Some(16), false),
        of(Format::Image(ImageFormat::Tiff), None, false),
        of(Format::OpenExr, None, false),
    ] {
        assert!(heavy.estimated_peak_bytes() * 2 > budget, "{:?}", heavy.format);
        assert!(
            heavy.estimated_peak_bytes() <= budget,
            "{:?} alone fits",
            heavy.format
        );
    }
    for light in [
        of(Format::Png, Some(16), true),
        of(Format::Image(ImageFormat::Tiff), None, true),
        of(Format::OpenExr, None, true),
        of(Format::Image(ImageFormat::Jpeg), None, false),
        of(Format::Png, Some(8), true),
        of(Format::Avif, None, false),
        of(Format::Heif, None, false),
    ] {
        assert!(light.estimated_peak_bytes() * 2 <= budget, "{:?}", light.format);
    }
    // Four 100 MP JPEGs fit at once; three 16-bit PNGs do not quite.
    assert!(of(Format::Image(ImageFormat::Jpeg), None, false).estimated_peak_bytes() * 4 <= budget);
    assert!(of(Format::Png, Some(16), true).estimated_peak_bytes() * 3 > budget);
}
