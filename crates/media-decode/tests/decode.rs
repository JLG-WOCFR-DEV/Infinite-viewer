//! The v2 path keeps each source's depth, reads its colour declaration and produces the working space.
//! Every fixture is built here, in memory; the P2.0 charts are measured by `v2-conformance`.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::Cursor;

use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::{Primaries, conversion};
use atlas_color_core::transfer::{pq_inverse_eotf, srgb_eotf};
use decoded_image::{AssumedColor, ColorSignal, DecodedImage, f16};
use exr::prelude::{Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage};
use image::metadata::Orientation;
use image::{DynamicImage, ImageEncoder, ImageFormat, Rgba32FImage};
use media_decode::{
    DecodeError, Format, Limits, decode_working, decode_working_named, detect, detect_named, orient,
};

#[cfg(not(target_os = "macos"))]
use media_decode::Deferred;

type TestResult = Result<(), Box<dyn Error>>;

const WIDTH: u32 = 512;

fn close3(actual: [f32; 4], expected: Rgb, tolerance: f64) -> bool {
    actual[..3]
        .iter()
        .zip(expected)
        .all(|(a, e)| (f64::from(*a) - e).abs() <= tolerance * e.abs().max(1.0))
}

fn pixel(image: &DecodedImage, x: u32, y: u32) -> Result<[f32; 4], Box<dyn Error>> {
    image
        .pixel(x, y)
        .ok_or_else(|| format!("no pixel {x},{y}").into())
}

/// A 512 × 1 16-bit PNG ramp over a narrow signal range, where 8 bits keep only a few levels. `chunks` are
/// written before the image data: the `png` encoder does not write `cICP` from its `Info`.
fn png16(
    configure: impl FnOnce(&mut png::Info<'_>),
    chunks: &[([u8; 4], &[u8])],
    signal: impl Fn(u32) -> u16,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut info = png::Info::with_size(WIDTH, 1);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Sixteen;
    configure(&mut info);
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info)?.write_header()?;
    for (name, data) in chunks {
        writer.write_chunk(png::chunk::ChunkType(*name), data)?;
    }
    let data: Vec<u8> = (0..WIDTH)
        .flat_map(|x| {
            let [hi, lo] = signal(x).to_be_bytes();
            [hi, lo, hi, lo, hi, lo]
        })
        .collect();
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(out)
}

fn distinct_greens(image: &DecodedImage) -> Result<usize, Box<dyn Error>> {
    let mut levels = BTreeSet::new();
    for x in 0..image.width() {
        levels.insert(pixel(image, x, 0)?[1].to_bits());
    }
    Ok(levels.len())
}

#[test]
fn sixteen_bit_png_keeps_its_levels_and_its_srgb_chunk() -> TestResult {
    let ramp = |x: u32| u16::try_from(26_000 + x * 4).unwrap_or(u16::MAX);
    let bytes = png16(
        |info| info.srgb = Some(png::SrgbRenderingIntent::Perceptual),
        &[],
        ramp,
    )?;
    assert_eq!(detect(&bytes)?, Format::Png);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().codec(), "png");
    assert_eq!(image.source().bits_per_sample(), 16);
    assert_eq!(*image.source().signal(), ColorSignal::NamedSrgb);
    let to_working = conversion(Primaries::Srgb, Primaries::Rec2020);
    let expected = |x: u32| {
        mul_vec(
            &to_working,
            [srgb_eotf(f64::from(ramp(x)) / f64::from(u16::MAX)); 3],
        )
    };
    for x in [0, 100, 511] {
        assert!(close3(pixel(&image, x, 0)?, expected(x), 1e-3), "x = {x}");
    }
    // 8 bits keep 9 levels of this ramp. f16 cannot keep all 512 of the source in linear light, but the decoder
    // loses nothing beyond that rounding.
    let f16_levels: BTreeSet<u16> = (0..WIDTH)
        .map(|x| f16::from_f64(expected(x)[1]).to_bits())
        .collect();
    assert!(f16_levels.len() > 150, "{}", f16_levels.len());
    assert_eq!(distinct_greens(&image)?, f16_levels.len());
    assert_eq!(image.working().hdr_headroom, Some(1.0));
    Ok(())
}

#[test]
fn pq_png_declared_by_cicp_keeps_its_highlights() -> TestResult {
    let nits = |x: u32| f64::from(x).mul_add(3.0, 100.0);
    let signal = |x: u32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a PQ signal in [0, 1] scaled to 16 bits"
        )]
        let value = (pq_inverse_eotf(nits(x)) * f64::from(u16::MAX)).round() as u16;
        value
    };
    let bytes = png16(|_| {}, &[(*b"cICP", &[9, 16, 0, 1])], signal)?;
    let image = decode_working(&bytes, Limits::default())?;
    assert!(matches!(
        image.source().signal(),
        ColorSignal::Cicp {
            primaries: 9,
            transfer: 16,
            ..
        }
    ));
    let brightest = pixel(&image, WIDTH - 1, 0)?;
    let expected = nits(WIDTH - 1) / 203.0;
    assert!(
        (f64::from(brightest[1]) - expected).abs() / expected < 2e-3,
        "{brightest:?} vs {expected}"
    );
    let headroom = image.working().hdr_headroom.ok_or("no headroom")?;
    assert!(headroom > 8.0, "{headroom}");
    Ok(())
}

#[test]
fn float_tiff_without_a_profile_is_linear_and_keeps_values_above_white() -> TestResult {
    let mut buffer = Rgba32FImage::new(4, 1);
    for (x, value) in [0.0_f32, 0.18, 1.0, 6.5].into_iter().enumerate() {
        buffer.put_pixel(u32::try_from(x)?, 0, image::Rgba([value, value, value, 0.5]));
    }
    let mut bytes = Vec::new();
    image::codecs::tiff::TiffEncoder::new(Cursor::new(&mut bytes)).write_image(
        DynamicImage::ImageRgba32F(buffer).as_bytes(),
        4,
        1,
        image::ExtendedColorType::Rgba32F,
    )?;
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().codec(), "tiff");
    assert!(image.source().float_samples() && image.source().bits_per_sample() == 32);
    assert_eq!(
        *image.source().signal(),
        ColorSignal::Assumed(AssumedColor::LinearRec709Default)
    );
    let bright = pixel(&image, 3, 0)?;
    assert!(close3(bright, [6.5; 3], 1e-3), "{bright:?}");
    assert!((bright[3] - 0.5).abs() < 1e-3, "straight alpha passes through");
    assert!(image.working().hdr_headroom.ok_or("no headroom")? >= 6.4);
    Ok(())
}

fn exr_bytes(
    values: [[f32; 3]; 4],
    chromaticities: Option<[[f32; 2]; 4]>,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let channels = SpecificChannels::rgb(|position: Vec2<usize>| {
        let [r, g, b] = values[position.x()];
        (f16::from_f32(r), f16::from_f32(g), f16::from_f32(b))
    });
    let layer = Layer::new(
        (4, 1),
        LayerAttributes::default(),
        Encoding::SMALL_LOSSLESS,
        channels,
    );
    let mut image = Image::from_layer(layer);
    image.attributes.chromaticities =
        chromaticities.map(|[r, g, b, w]| exr::meta::attribute::Chromaticities {
            red: Vec2(r[0], r[1]),
            green: Vec2(g[0], g[1]),
            blue: Vec2(b[0], b[1]),
            white: Vec2(w[0], w[1]),
        });
    let mut out = Cursor::new(Vec::new());
    image.write().non_parallel().to_buffered(&mut out)?;
    Ok(out.into_inner())
}

#[test]
fn half_float_exr_reads_its_chromaticities_and_sanitises_non_finite_values() -> TestResult {
    let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]];
    let values = [
        [1.0, 0.0, 0.0],
        [4.0, 4.0, 4.0],
        [f32::NAN, 0.5, 0.5],
        [f32::INFINITY, 0.0, 0.0],
    ];
    let bytes = exr_bytes(values, Some(p3))?;
    assert_eq!(detect(&bytes)?, Format::OpenExr);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().codec(), "openexr");
    assert_eq!(image.source().bits_per_sample(), 16);
    assert!(matches!(image.source().signal(), ColorSignal::Chromaticities(_)));
    let red = pixel(&image, 0, 0)?;
    let expected = mul_vec(
        &conversion(Primaries::DisplayP3, Primaries::Rec2020),
        [1.0, 0.0, 0.0],
    );
    assert!(close3(red, expected, 2e-3), "{red:?} vs {expected:?}");
    assert!(close3(pixel(&image, 1, 0)?, [4.0; 3], 2e-3));
    // NaN becomes 0; infinity is clamped to the largest f16, never emitted.
    let nan = pixel(&image, 2, 0)?;
    let infinite = pixel(&image, 3, 0)?;
    assert!(
        nan.iter().chain(&infinite).all(|v| v.is_finite()),
        "{nan:?} {infinite:?}"
    );
    assert!(infinite[0] > 60_000.0, "{infinite:?}");

    let default = decode_working(&exr_bytes(values, None)?, Limits::default())?;
    assert_eq!(
        *default.source().signal(),
        ColorSignal::Assumed(AssumedColor::LinearRec709Default)
    );
    Ok(())
}

#[test]
fn icc_profiles_and_gray_samples_go_through_color_management() -> TestResult {
    let mut profile = moxcms::ColorProfile::new_display_p3();
    profile.cicp = None;
    let icc = profile.encode()?;
    let mut info = png::Info::with_size(2, 1);
    info.color_type = png::ColorType::Grayscale;
    info.bit_depth = png::BitDepth::Sixteen;
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info)?.write_header()?;
    writer.write_image_data(&[0x80, 0x00, 0xff, 0xff])?;
    writer.finish()?;
    let gray = decode_working(&out, Limits::default())?;
    let mid = srgb_eotf(f64::from(0x8000_u16) / f64::from(u16::MAX));
    assert!(
        close3(pixel(&gray, 0, 0)?, [mid; 3], 1e-3),
        "gray is replicated to RGB"
    );

    let mut info = png::Info::with_size(WIDTH, 1);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Sixteen;
    info.icc_profile = Some(icc.into());
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info)?.write_header()?;
    // Red at x = 0, white at x = 1, black elsewhere.
    let data: Vec<u8> = (0..WIDTH)
        .flat_map(|x| match x {
            0 => [0xff, 0xff, 0, 0, 0, 0],
            1 => [0xff; 6],
            _ => [0; 6],
        })
        .collect();
    writer.write_image_data(&data)?;
    writer.finish()?;
    let image = decode_working(&out, Limits::default())?;
    // Regression: P3 white converted through the profile lands a hair above 1.0; it is still SDR.
    assert_eq!(image.working().hdr_headroom, Some(1.0));
    let ColorSignal::Icc(summary) = image.source().signal() else {
        return Err("not read as ICC".into());
    };
    assert!(summary.matrix_shaper());
    let expected = mul_vec(
        &conversion(Primaries::DisplayP3, Primaries::Rec2020),
        [1.0, 0.0, 0.0],
    );
    assert!(close3(pixel(&image, 0, 0)?, expected, 2e-3));
    Ok(())
}

#[test]
fn eight_bit_jpeg_decodes_through_the_image_crate() -> TestResult {
    let source = image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100).write_image(
        source.as_raw(),
        8,
        8,
        image::ExtendedColorType::Rgb8,
    )?;
    assert_eq!(detect(&bytes)?, Format::Image(ImageFormat::Jpeg));
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().codec(), "jpeg");
    assert_eq!(image.source().bits_per_sample(), 8);
    assert_eq!(
        *image.source().signal(),
        ColorSignal::Assumed(AssumedColor::SrgbDefault)
    );
    let expected = mul_vec(
        &conversion(Primaries::Srgb, Primaries::Rec2020),
        [200.0, 100.0, 50.0].map(|v: f64| srgb_eotf(v / 255.0)),
    );
    assert!(
        close3(pixel(&image, 4, 4)?, expected, 0.02),
        "JPEG quantisation only"
    );
    Ok(())
}

#[test]
fn orientation_matches_the_image_crate_for_all_eight_cases() {
    let (width, height) = (3_u32, 2_u32);
    let source = Rgba32FImage::from_fn(width, height, |x, y| {
        #[allow(clippy::cast_precision_loss, reason = "small test coordinates")]
        let v = (y * width + x) as f32;
        image::Rgba([v, v + 0.5, 0.0, 1.0])
    });
    let pixels: Vec<f16> = source.as_raw().iter().copied().map(f16::from_f32).collect();
    for orientation in [
        Orientation::NoTransforms,
        Orientation::Rotate90,
        Orientation::Rotate180,
        Orientation::Rotate270,
        Orientation::FlipHorizontal,
        Orientation::FlipVertical,
        Orientation::Rotate90FlipH,
        Orientation::Rotate270FlipH,
    ] {
        let mut expected = DynamicImage::ImageRgba32F(source.clone());
        expected.apply_orientation(orientation);
        let (actual, w, h) = orient(pixels.clone(), width, height, orientation);
        assert_eq!((w, h), (expected.width(), expected.height()), "{orientation:?}");
        let actual: Vec<f32> = actual.into_iter().map(f16::to_f32).collect();
        assert_eq!(actual, expected.into_rgba32f().into_raw(), "{orientation:?}");
    }
}

#[test]
fn limits_and_unsupported_formats_are_refused() -> TestResult {
    let bytes = png16(|_| {}, &[], |_| 0)?;
    assert_eq!(
        decode_working(&bytes, Limits { max_pixels: 100 }),
        Err(DecodeError::TooManyPixels {
            width: WIDTH,
            height: 1
        })
    );
    assert_eq!(detect(b"not an image"), Err(DecodeError::UnsupportedFormat));
    assert_eq!(detect(&[0xff, 0x0a, 0x00])?, Format::JpegXl);
    assert_eq!(detect(b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf")?, Format::Avif);
    Ok(())
}

/// Lossy wavelets ring past the nominal range at hard edges. A JPEG 2000 sample is an integer of limited range, so this
/// must not read as HDR highlights in an SDR file.
#[test]
fn jpeg2000_overshoot_stays_in_the_nominal_range() -> TestResult {
    let image = media_decode::decode_working(
        &fixture(include_str!(
            "../../../tests/fixtures/openjpeg-overshoot-grey-64x64.j2k.b64"
        ))?,
        Limits::default(),
    )?;
    let peak = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| &pixel[..3])
        .fold(0.0_f32, |peak, value| peak.max(value.to_f32()));
    assert!(peak <= 1.0, "peak {peak}");
    Ok(())
}

#[test]
fn sixteen_bit_jpeg2000_keeps_its_precision() -> TestResult {
    use base64::Engine as _;
    let encoded = include_str!("../../../tests/fixtures/openjpeg-lossless-rgb16-64x4.jp2.b64");
    let bytes =
        base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())?;
    assert_eq!(detect(&bytes)?, Format::Jpeg2000);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!((image.width(), image.height()), (64, 4));
    assert_eq!(image.source().codec(), "jpeg2000");
    assert_eq!(image.source().bits_per_sample(), 16);
    assert_eq!(*image.source().signal(), ColorSignal::NamedSrgb);
    let to_working = conversion(Primaries::Srgb, Primaries::Rec2020);
    for (x, y) in [(0, 0), (31, 2), (63, 3)] {
        let codes = [20_000 + x * 5 + y * 1_000, 40_000 - x * 3, 1_000 * y + x];
        let linear = codes.map(|code| srgb_eotf(f64::from(code) / f64::from(u16::MAX)));
        assert!(
            close3(pixel(&image, x, y)?, mul_vec(&to_working, linear), 1e-3),
            "{x},{y}"
        );
    }
    // Every pixel of the 16-bit ramp lands where f16 rounding of the exact value puts it: nothing is lost to an
    // intermediate 8-bit step.
    let expected = |x: u32, y: u32| {
        let codes = [20_000 + x * 5 + y * 1_000, 40_000 - x * 3, 1_000 * y + x];
        mul_vec(
            &to_working,
            codes.map(|code| srgb_eotf(f64::from(code) / f64::from(u16::MAX))),
        )
    };
    for y in 0..4 {
        for x in 0..64 {
            let decoded = pixel(&image, x, y)?;
            for (channel, exact) in decoded.iter().zip(expected(x, y)) {
                let rounded = f16::from_f64(exact).to_f32();
                assert!(
                    (channel - rounded).abs() <= rounded.abs() * 2e-3,
                    "{x},{y}: {channel} vs {rounded}"
                );
            }
        }
    }
    Ok(())
}

/// A 2 × 1 16-bit RGB PSD with raw planar data and, optionally, an ICC profile resource.
fn psd16(planes: [[u16; 2]; 3], icc: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    bytes.extend_from_slice(&1_u32.to_be_bytes());
    bytes.extend_from_slice(&2_u32.to_be_bytes());
    bytes.extend_from_slice(&16_u16.to_be_bytes());
    bytes.extend_from_slice(&3_u16.to_be_bytes());
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    let mut resources = Vec::new();
    if let Some(profile) = icc {
        resources.extend_from_slice(b"8BIM\x04\x0f\0\0");
        resources.extend_from_slice(&u32::try_from(profile.len()).unwrap_or(u32::MAX).to_be_bytes());
        resources.extend_from_slice(profile);
        if profile.len() % 2 == 1 {
            resources.push(0);
        }
    }
    bytes.extend_from_slice(&u32::try_from(resources.len()).unwrap_or(u32::MAX).to_be_bytes());
    bytes.extend_from_slice(&resources);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(&0_u16.to_be_bytes());
    for plane in planes {
        for value in plane {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
    }
    bytes
}

#[test]
fn sixteen_bit_psd_keeps_its_precision_and_its_profile() -> TestResult {
    let plain = psd16([[30_000, 30_040], [30_000, 30_040], [30_000, 30_040]], None);
    assert_eq!(detect(&plain)?, Format::Psd);
    let image = decode_working(&plain, Limits::default())?;
    assert_eq!(image.source().codec(), "psd");
    assert_eq!(image.source().bits_per_sample(), 16);
    assert_eq!(
        *image.source().signal(),
        ColorSignal::Assumed(AssumedColor::SrgbDefault)
    );
    // 30000 and 30040 are one 8-bit level apart at most; at 16 bits they stay distinct and exact.
    for (x, code) in [(0, 30_000_u16), (1, 30_040)] {
        let grey = srgb_eotf(f64::from(code) / f64::from(u16::MAX));
        assert!(close3(pixel(&image, x, 0)?, [grey; 3], 1e-3), "x = {x}");
    }
    assert_ne!(
        pixel(&image, 0, 0)?[1].to_bits(),
        pixel(&image, 1, 0)?[1].to_bits()
    );

    let mut profile = moxcms::ColorProfile::new_display_p3();
    profile.cicp = None;
    let icc = profile.encode()?;
    let tagged = psd16([[u16::MAX, 0], [0, 0], [0, 0]], Some(&icc));
    let image = decode_working(&tagged, Limits::default())?;
    assert!(matches!(image.source().signal(), ColorSignal::Icc(_)));
    let expected = mul_vec(
        &conversion(Primaries::DisplayP3, Primaries::Rec2020),
        [1.0, 0.0, 0.0],
    );
    assert!(close3(pixel(&image, 0, 0)?, expected, 2e-3));
    Ok(())
}

fn fixture(encoded: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    use base64::Engine as _;
    Ok(base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())?)
}

/// The working value of an 8-bit sRGB pixel: what an 8-bit source holds, with no precision added.
fn srgb8_working(rgb: [u8; 3]) -> Rgb {
    mul_vec(
        &conversion(Primaries::Srgb, Primaries::Rec2020),
        rgb.map(|v| srgb_eotf(f64::from(v) / 255.0)),
    )
}

#[test]
fn raw_files_decode_their_largest_embedded_jpeg_like_v1() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/dng-embedded-preview-32x32.dng.b64"
    ))?;
    assert_eq!(
        detect_named(&bytes, Some("DNG"))?,
        Format::Raw(atlas_raw_preview_codec::RawFormat::Dng)
    );
    let image = decode_working_named(&bytes, Some("dng"), Limits::default())?;
    assert_eq!(image.source().codec(), "raw-preview");
    assert_eq!(image.source().bits_per_sample(), 8);
    let v1 = atlas_raw_preview_codec::decode_raw_preview(
        &bytes,
        atlas_raw_preview_codec::RawFormat::Dng,
        32,
        u64::MAX,
    )?;
    assert_eq!((image.width(), image.height()), (v1.width, v1.height));
    // The same 8-bit samples as the V1 preview, widened to the working space.
    for (index, rgba) in v1.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (u32::try_from(index)? % v1.width, u32::try_from(index)? / v1.width);
        assert!(
            close3(
                pixel(&image, x, y)?,
                srgb8_working([rgba[0], rgba[1], rgba[2]]),
                2e-3
            ),
            "{x},{y}"
        );
    }
    Ok(())
}

#[test]
fn svg_renders_at_its_intrinsic_size_in_srgb() -> TestResult {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"><rect width="5" height="5" fill="#ff0000"/></svg>"##;
    assert_eq!(detect(svg)?, Format::Svg);
    let image = decode_working(svg, Limits::default())?;
    assert_eq!((image.width(), image.height()), (10, 5));
    assert_eq!(image.source().codec(), "svg");
    assert_eq!(
        *image.source().signal(),
        ColorSignal::Assumed(AssumedColor::SrgbDefault)
    );
    assert!(close3(pixel(&image, 2, 2)?, srgb8_working([255, 0, 0]), 2e-3));
    assert!(
        pixel(&image, 8, 2)?[3].abs() < 1e-3,
        "transparent outside the rectangle"
    );

    let svgz = fixture(include_str!("../../../tests/fixtures/svgz-red-40x20.svgz.b64"))?;
    assert_eq!(detect_named(&svgz, Some("svgz"))?, Format::Svgz);
    let image = decode_working_named(&svgz, Some("svgz"), Limits::default())?;
    assert_eq!((image.width(), image.height()), (40, 20));
    assert_eq!(image.source().codec(), "svgz");
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn ten_bit_hdr_heic_decodes_through_imageio_into_the_working_space() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/macos-imageio-pq-10bit-256x48.heic.b64"
    ))?;
    assert_eq!(detect(&bytes)?, Format::Heif);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!((image.width(), image.height()), (256, 48));
    assert_eq!(image.source().codec(), "heif");
    assert_eq!(image.source().bits_per_sample(), 10);
    assert!(matches!(image.source().signal(), ColorSignal::Icc(_)));
    // Chart patch 15 (x 248, y 8) holds 40× reference white; HEVC at 10 bits keeps it within a few percent.
    let peak = pixel(&image, 248, 8)?;
    assert!((peak[1] - 40.0).abs() / 40.0 < 0.03, "{peak:?}");
    assert!(image.working().hdr_headroom.ok_or("no headroom")? > 35.0);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
#[test]
fn heif_waits_for_its_platform_session_outside_macos() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/macos-imageio-pq-10bit-256x48.heic.b64"
    ))?;
    assert_eq!(
        decode_working(&bytes, Limits::default()),
        Err(DecodeError::Deferred(Deferred::Heif))
    );
    Ok(())
}

/// A chart patch's centre: patches are 16 × 16, from the P2.0 chart layout.
fn patch(image: &DecodedImage, index: u32) -> Result<[f32; 4], Box<dyn Error>> {
    pixel(image, (index % 16) * 16 + 8, (index / 16) * 16 + 8)
}

fn relative_error(actual: f32, expected: f32) -> f32 {
    (actual - expected).abs() / expected.abs().max(1.0)
}

#[test]
fn twelve_bit_pq_avif_decodes_through_libdav1d() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/ffmpeg-av1-pq-12bit-444-256x48.avif.b64"
    ))?;
    assert_eq!(detect(&bytes)?, Format::Avif);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!((image.width(), image.height()), (256, 48));
    assert_eq!(image.source().codec(), "avif");
    assert_eq!(image.source().bits_per_sample(), 12);
    assert!(matches!(
        image.source().signal(),
        ColorSignal::Cicp {
            primaries: 9,
            transfer: 16,
            ..
        }
    ));
    // Patch 15 holds 40× reference white. ffmpeg's RGB to 12-bit YCbCr conversion moves it by 3.7 %, the same with
    // libdav1d, `avif-rust` and ImageIO in the D10 measurement.
    let peak = patch(&image, 15)?;
    assert!(relative_error(peak[1], 40.0) < 0.05, "{peak:?}");
    assert!(image.working().hdr_headroom.ok_or("no headroom")? > 35.0);
    Ok(())
}

#[test]
fn ten_bit_hlg_avif_keeps_saturated_colours_on_the_bt2100_gain() -> TestResult {
    // Regression for the ImageIO deviation measured for D10: HLG applied per channel lifts saturated blue to 1.55.
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/ffmpeg-av1-hlg-10bit-420-256x48.avif.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().bits_per_sample(), 10);
    let blue = patch(&image, 18)?;
    assert!(relative_error(blue[2], 1.0) < 0.05, "{blue:?}");
    assert!(blue[0].abs() < 0.05 && blue[1].abs() < 0.05, "{blue:?}");
    let peak = patch(&image, 15)?;
    assert!(relative_error(peak[1], 4.9) < 0.03, "{peak:?}");
    Ok(())
}

#[test]
fn avif_with_an_icc_profile_reads_it_from_the_container() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/sips-av1-display-p3-icc-256x48.avif.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert!(matches!(image.source().signal(), ColorSignal::Icc(_)));
    assert!(image.source().bits_per_sample() > 8);
    // Patch 16 is Display P3 red, outside sRGB: [0.754, 0.046, -0.001] in the working space.
    assert!(close3(patch(&image, 16)?, [0.7538, 0.0457, -0.0012], 0.02));
    Ok(())
}

#[test]
fn avif_alpha_and_irot_come_from_the_container() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/libavif-alpha-irot.avif.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!((image.width(), image.height()), (256, 512));
    let alphas: Vec<f32> = (0..512)
        .step_by(8)
        .flat_map(|y| (0..256).step_by(8).map(move |x| (x, y)))
        .map(|(x, y)| pixel(&image, x, y).map(|p| p[3]))
        .collect::<Result<_, _>>()?;
    assert!(alphas.iter().any(|a| *a < 0.99));
    assert!(alphas.iter().any(|a| (*a - 1.0).abs() < 1e-3));
    Ok(())
}

#[test]
fn lossless_pq_jpeg_xl_decodes_exactly() -> TestResult {
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/cjxl-lossless-pq-16bit-256x48.jxl.b64"
    ))?;
    assert_eq!(detect(&bytes)?, Format::JpegXl);
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!((image.width(), image.height()), (256, 48));
    assert_eq!(image.source().codec(), "jpeg-xl");
    assert_eq!(image.source().bits_per_sample(), 16);
    let peak = patch(&image, 15)?;
    // Lossless 16-bit: only the f16 output rounds.
    assert!(relative_error(peak[1], 40.0) < 2e-3, "{peak:?}");
    assert!(image.working().hdr_headroom.ok_or("no headroom")? > 39.0);
    Ok(())
}

#[test]
fn jpeg_xl_with_an_icc_profile_uses_the_original_profile() -> TestResult {
    // Regression: `rendered_icc()` synthesises wrong colorants for an ICC-tagged, non-XYB image.
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/cjxl-lossless-display-p3-icc-16bit-256x48.jxl.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert!(matches!(image.source().signal(), ColorSignal::Icc(_)));
    assert!(close3(patch(&image, 16)?, [0.7538, 0.0457, -0.0012], 2e-3));
    Ok(())
}

#[test]
fn lossy_xyb_hlg_jpeg_xl_keeps_saturated_colours_like_libjxl() -> TestResult {
    // Regression: rendered to HLG, saturated blue came out at 0.48; libjxl (`djxl`) gives 1.000 for this patch.
    // The cause is `jxl-oxide`'s clamp of XYB to linear sRGB before other primaries.
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/cjxl-xyb-hlg-256x48.jxl.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert!(matches!(
        image.source().signal(),
        ColorSignal::Cicp {
            primaries: 1,
            transfer: 8,
            ..
        }
    ));
    let blue = patch(&image, 18)?;
    assert!(relative_error(blue[2], 1.0) < 0.05, "{blue:?}");
    let peak = patch(&image, 15)?;
    assert!(relative_error(peak[1], 4.9) < 0.03, "{peak:?}");
    Ok(())
}

#[test]
fn integer_jpeg_xl_is_clamped_to_its_nominal_range() -> TestResult {
    // Regression: lossy modular coding leaves samples below 0 and above 1 (libjxl's float output reaches -0.129
    // here); the conformance file `sunset_logo` was ΔE 8.5 from its reference until they were clamped.
    let bytes = fixture(include_str!(
        "../../../tests/fixtures/cjxl-lossy-modular-16bit-256x48.jxl.b64"
    ))?;
    let image = decode_working(&bytes, Limits::default())?;
    assert_eq!(image.source().bits_per_sample(), 16);
    let (low, high) = image
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().map(|v| v.to_f32()))
        .fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v), high.max(v)));
    // Unclamped, -0.129 is about -0.015 in linear light; clamped, only the primaries matrix rounds below 0.
    assert!(low > -1e-3 && high <= 1.0 + 2e-3, "{low} {high}");
    Ok(())
}

/// Regression: the `image` crate refuses TIFF RGB at 10, 12, 14 and 24 bits, and reads 32-bit unsigned samples as
/// unnormalised floats, which saturated. `GraphicsMagick` wrote the `libtiff`
/// test image at each depth from one source; `tiffcp` rewrote two of them little-endian, tiled with LZW and with
/// `PackBits`. Each must match the 16-bit file within one code of the data's precision, through the sRGB slope (at
/// most 2.3) and f16 rounding. The 24-bit file came from an 8-bit build of `GraphicsMagick`, so it holds 8-bit
/// data.
#[test]
fn odd_depth_tiff_matches_the_sixteen_bit_file() -> TestResult {
    let reference = media_decode::decode_working(
        &fixture(include_str!(
            "../../../tests/fixtures/libtiff-flower-rgb-16-73x43.tif.b64"
        ))?,
        Limits::default(),
    )?;
    let variants = [
        (
            10,
            10,
            fixture(include_str!(
                "../../../tests/fixtures/libtiff-flower-rgb-10-73x43.tif.b64"
            ))?,
        ),
        (
            12,
            12,
            fixture(include_str!(
                "../../../tests/fixtures/tiffcp-flower-rgb-12-lzw-tiled-73x43.tif.b64"
            ))?,
        ),
        (
            14,
            14,
            fixture(include_str!(
                "../../../tests/fixtures/tiffcp-flower-rgb-14-packbits-73x43.tif.b64"
            ))?,
        ),
        (
            24,
            8,
            fixture(include_str!(
                "../../../tests/fixtures/libtiff-flower-rgb-24-73x43.tif.b64"
            ))?,
        ),
        (
            32,
            16,
            fixture(include_str!(
                "../../../tests/fixtures/libtiff-flower-rgb-32-73x43.tif.b64"
            ))?,
        ),
    ];
    for (bits, data_bits, bytes) in variants {
        let image = media_decode::decode_working(&bytes, Limits::default())?;
        assert_eq!((image.width(), image.height()), (73, 43));
        assert_eq!(image.source().codec(), "tiff");
        assert_eq!(image.source().bits_per_sample(), bits);
        let worst = image
            .pixels()
            .iter()
            .zip(reference.pixels())
            .map(|(a, b)| (a.to_f32() - b.to_f32()).abs())
            .fold(0.0_f32, f32::max);
        let code = 1.0 / f32::from(u16::try_from((1_u32 << data_bits) - 1)?);
        assert!(worst <= code.mul_add(2.3, 5e-4), "{bits} bits: {worst}");
    }
    Ok(())
}

/// An `OpenEXR` file of `width` × 1 pixels with arbitrary float channels.
fn exr_channels(
    width: usize,
    channels: &[(&str, Vec<f32>)],
    chromaticities: Option<[[f32; 2]; 4]>,
) -> Result<Vec<u8>, Box<dyn Error>> {
    use exr::prelude::{AnyChannel, AnyChannels, FlatSamples, SmallVec};
    let list: SmallVec<[AnyChannel<FlatSamples>; 4]> = channels
        .iter()
        .map(|(name, values)| AnyChannel::new(*name, FlatSamples::F32(values.clone())))
        .collect();
    let layer = Layer::new(
        (width, 1),
        LayerAttributes::default(),
        Encoding::SMALL_LOSSLESS,
        AnyChannels::sort(list),
    );
    let mut image = Image::from_layer(layer);
    image.attributes.chromaticities =
        chromaticities.map(|[r, g, b, w]| exr::meta::attribute::Chromaticities {
            red: Vec2(r[0], r[1]),
            green: Vec2(g[0], g[1]),
            blue: Vec2(b[0], b[1]),
            white: Vec2(w[0], w[1]),
        });
    let mut out = Cursor::new(Vec::new());
    image.write().non_parallel().to_buffered(&mut out)?;
    Ok(out.into_inner())
}

/// Regression: an `OpenEXR` file without R, G and B was refused, such as the lone G channel of `WideFloatRange`.
/// A lone channel and luminance are grey; a missing colour channel among R, G and B is 0.
#[test]
fn exr_without_full_rgb_reads_grey_or_fills_the_missing_channel() -> TestResult {
    let lone = decode_working(
        &exr_channels(2, &[("G", vec![0.5, 2.0])], None)?,
        Limits::default(),
    )?;
    assert_eq!(lone.source().bits_per_sample(), 32);
    assert!(close3(pixel(&lone, 0, 0)?, [0.5; 3], 2e-3));
    assert!(close3(pixel(&lone, 1, 0)?, [2.0; 3], 2e-3));
    let luminance = decode_working(
        &exr_channels(1, &[("Y", vec![0.25]), ("A", vec![1.0])], None)?,
        Limits::default(),
    )?;
    assert!(close3(pixel(&luminance, 0, 0)?, [0.25; 3], 2e-3));
    let two = decode_working(
        &exr_channels(1, &[("R", vec![0.5]), ("G", vec![0.25])], None)?,
        Limits::default(),
    )?;
    let expected = mul_vec(&conversion(Primaries::Srgb, Primaries::Rec2020), [0.5, 0.25, 0.0]);
    assert!(close3(pixel(&two, 0, 0)?, expected, 2e-3));
    assert!(
        decode_working(
            &exr_channels(1, &[("Z", vec![1.0]), ("depth", vec![2.0])], None)?,
            Limits::default()
        )
        .is_err()
    );
    Ok(())
}

/// Regression: `OpenEXR` colour is premultiplied by alpha, and the working space holds straight alpha.
#[test]
fn exr_alpha_is_divided_out_of_the_colour() -> TestResult {
    let premultiplied = decode_working(
        &exr_channels(
            1,
            &[
                ("R", vec![0.25]),
                ("G", vec![0.5]),
                ("B", vec![0.0]),
                ("A", vec![0.5]),
            ],
            None,
        )?,
        Limits::default(),
    )?;
    let expected = mul_vec(&conversion(Primaries::Srgb, Primaries::Rec2020), [0.5, 1.0, 0.0]);
    let decoded = pixel(&premultiplied, 0, 0)?;
    assert!(close3(decoded, expected, 2e-3), "{decoded:?} vs {expected:?}");
    assert!((decoded[3] - 0.5).abs() < 1e-3);
    Ok(())
}

/// What `OpenEXR` 3.5.2's `RgbaInputFile` reads back at each patch centre of the luminance and chroma charts: RGBA in
/// the file's primaries, colour premultiplied. The charts are lossy (chroma at half resolution, rounded), so this,
/// not the values written, is the reference. `tests/fixtures/README.md` gives the generator.
#[cfg(target_os = "macos")]
const YC_REC709_OPENEXR: [[f32; 4]; 8] = [
    [0.995_605_47, 0.998_046_9, 1.030_273_4, 1.0],
    [0.181_762_7, 0.179_199_22, 0.178_710_94, 1.0],
    [0.791_015_6, 0.202_636_72, 0.100_097_656, 1.0],
    [0.108_947_754, 0.597_167_97, 0.203_369_14, 1.0],
    [0.051_879_883, 0.099_914_55, 0.697_265_6, 1.0],
    [3.990_234_4, 3.503_906_3, 3.103_515_6, 1.0],
    [0.602_539_06, 0.498_046_88, 0.053_405_76, 1.0],
    [0.150_268_55, 0.200_683_6, 0.247_802_73, 1.0],
];
#[cfg(target_os = "macos")]
const YCA_XYZ_OPENEXR: [[f32; 4]; 8] = [
    [0.996_582_03, 1.0, 1.041_992_2, 1.0],
    [0.183_593_75, 0.179_687_5, 0.178_955_08, 1.0],
    [0.788_085_94, 0.200_195_31, 0.100_097_656, 1.0],
    [0.122_192_38, 0.601_562_5, 0.206_787_11, 1.0],
    [0.050_842_285, 0.100_097_656, 0.687_988_3, 1.0],
    [3.978_515_6, 3.5, 3.136_718_8, 1.0],
    [0.607_421_9, 0.5, 0.054_687_5, 1.0],
    [0.150_146_48, 0.200_195_31, 0.247_070_31, 0.5],
];

/// Regression: `exr` refuses chroma subsampling, so luminance and chroma files (Y, RY, BY at half resolution) were
/// refused. On macOS `ImageIO` rebuilds RGB; its samples must follow the file's chromaticities, white E included,
/// without `ColorSync`'s adaptation, and lose the premultiplication. The reference is `OpenEXR`'s own decode,
/// written as RGB with the same chromaticities.
#[cfg(target_os = "macos")]
#[test]
fn subsampled_luminance_chroma_exr_follows_its_chromaticities() -> TestResult {
    let xyz = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [1.0 / 3.0, 1.0 / 3.0]];
    let charts = [
        (
            fixture(include_str!(
                "../../../tests/fixtures/openexr-yc-rec709-64x32.exr.b64"
            ))?,
            None,
            YC_REC709_OPENEXR,
        ),
        (
            fixture(include_str!(
                "../../../tests/fixtures/openexr-yca-xyz-64x32.exr.b64"
            ))?,
            Some(xyz),
            YCA_XYZ_OPENEXR,
        ),
    ];
    for (bytes, chromaticities, openexr) in charts {
        let image = decode_working(&bytes, Limits::default())?;
        assert_eq!((image.width(), image.height()), (64, 32));
        assert_eq!(image.source().bits_per_sample(), 16);
        let straight = |c: usize| openexr.iter().map(|p| p[c] / p[3]).collect();
        let reference = decode_working(
            &exr_channels(
                8,
                &[("R", straight(0)), ("G", straight(1)), ("B", straight(2))],
                chromaticities,
            )?,
            Limits::default(),
        )?;
        for (index, decoded) in openexr.iter().enumerate() {
            let x = u32::try_from(index % 4)? * 16 + 8;
            let y = u32::try_from(index / 4)? * 16 + 8;
            let actual = pixel(&image, x, y)?;
            let expected = pixel(&reference, u32::try_from(index)?, 0)?;
            let worst = (0..3)
                .map(|c| relative_error(actual[c], expected[c]))
                .fold(0.0_f32, f32::max);
            assert!(worst <= 2e-3, "patch {index}: {actual:?} vs {expected:?}");
            assert!(
                (actual[3] - decoded[3]).abs() < 1e-3,
                "patch {index} alpha {}",
                actual[3]
            );
        }
    }
    Ok(())
}

/// The gain map fixtures, written by `ImageIO` from one HDR image: Apple's in HEIC, ISO 21496-1 in HEIC, JPEG and AVIF.
fn gain_map_fixtures() -> Result<Vec<(&'static str, Vec<u8>)>, Box<dyn Error>> {
    Ok(vec![
        (
            "apple heic",
            fixture(include_str!(
                "../../../tests/fixtures/imageio-apple-gainmap-192x256.heic.b64"
            ))?,
        ),
        (
            "iso heic",
            fixture(include_str!(
                "../../../tests/fixtures/imageio-iso-gainmap-192x256.heic.b64"
            ))?,
        ),
        (
            "iso jpeg",
            fixture(include_str!(
                "../../../tests/fixtures/imageio-iso-gainmap-192x256.jpg.b64"
            ))?,
        ),
        (
            "iso avif",
            fixture(include_str!(
                "../../../tests/fixtures/imageio-iso-gainmap-192x256.avif.b64"
            ))?,
        ),
    ])
}

/// The CPU application at full weight stays within 2 % of `ImageIO`'s own HDR decode, for every kind of map.
#[cfg(target_os = "macos")]
#[test]
fn gain_maps_apply_like_image_io() -> TestResult {
    for (name, bytes) in gain_map_fixtures()? {
        let image = decode_working(&bytes, Limits::default())?;
        let map = image.gain_map().ok_or(name)?;
        assert_eq!((image.width(), image.height()), (192, 256), "{name}");
        assert_eq!(map.application_primaries(), Primaries::DisplayP3, "{name}");
        let alternate = map.metadata().alternate_hdr_headroom();
        assert!((alternate - 2.18).abs() < 1e-2, "{name}: {alternate}");
        let ours = image.with_gain_map_applied(alternate).ok_or(name)?;
        let reference = atlas_platform_image_codec::decode_apple_float_hdr(&bytes, u64::MAX)?;
        let (mut relative, mut count, mut peak, mut reference_peak) = (0.0_f64, 0_u32, 0.0_f32, 0.0_f32);
        for (a, b) in ours
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.rgba_f16.as_chunks::<4>().0.iter())
        {
            for c in 0..3 {
                let (a, b) = (a[c].to_f32(), f16::from_bits(b[c]).to_f32());
                relative += f64::from((a - b).abs() / b.abs().max(0.05));
                count += 1;
                peak = peak.max(a);
                reference_peak = reference_peak.max(b);
            }
        }
        let mean = relative / f64::from(count);
        assert!(mean < 0.02, "{name}: mean relative error {mean}");
        assert!(
            relative_error(peak, reference_peak) < 0.03,
            "{name}: {peak} {reference_peak}"
        );
        // The display that shows the base gets the base.
        let base = image.with_gain_map_applied(0.0).ok_or(name)?;
        assert!(
            base.iter()
                .zip(image.pixels())
                .all(|(a, b)| (a.to_f32() - b.to_f32()).abs() < 2e-3),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn jpeg_and_avif_gain_maps_read_without_the_platform() -> TestResult {
    for (name, bytes) in gain_map_fixtures()? {
        if name.ends_with("heic") {
            continue;
        }
        let image = decode_working(&bytes, Limits::default())?;
        let map = image.gain_map().ok_or(name)?;
        assert_eq!(
            (map.width(), map.height(), map.channels()),
            (96, 128, 1),
            "{name}"
        );
        let channel = map.metadata().channels()[0];
        assert!((channel.gain_max() - 2.18).abs() < 1e-2, "{name}");
        assert!((channel.base_offset() - 1e-4).abs() < 1e-6, "{name}");
        assert!(map.metadata().use_base_color_space(), "{name}");
    }
    Ok(())
}

/// A gain map that cannot be read leaves the base image, never a refusal.
#[test]
fn a_damaged_gain_map_leaves_the_base() -> TestResult {
    let encoded = include_str!("../../../tests/fixtures/imageio-iso-gainmap-192x256.jpg.b64");
    let intact = decode_working(&fixture(encoded)?, Limits::default())?;
    assert!(intact.gain_map().is_some());
    let mut bytes = fixture(encoded)?;
    let second = bytes
        .windows(3)
        .skip(2)
        .position(|window| window == [0xff, 0xd8, 0xff])
        .ok_or("no second image")?
        + 2;
    // The index now points past the end of the file.
    bytes.truncate(second + 40);
    let image = decode_working(&bytes, Limits::default())?;
    assert!(image.gain_map().is_none());
    assert_eq!(image.pixels(), intact.pixels());
    // The secondary image is there but its data is not a JPEG picture.
    let mut bytes = fixture(encoded)?;
    bytes[second + 2..].fill(0);
    let image = decode_working(&bytes, Limits::default())?;
    assert!(image.gain_map().is_none());
    Ok(())
}
