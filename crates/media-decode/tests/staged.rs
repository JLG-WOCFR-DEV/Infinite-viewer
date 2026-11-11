//! Staged decoding (lot B2): converting into a buffer the caller owns gives exactly the image that the one-step
//! decode gives, for every fixture of the repository, turned or not, with or without a gain map.

use std::error::Error;
use std::path::Path;

use base64::Engine as _;
use decoded_image::f16;
use media_decode::{DecodeError, Limits, decode_staged, decode_working_named};

type TestResult = Result<(), Box<dyn Error>>;

fn fixtures() -> Result<Vec<(String, Vec<u8>)>, Box<dyn Error>> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut fixtures = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".b64"))
        else {
            continue;
        };
        let encoded: String = std::fs::read_to_string(&path)?.split_whitespace().collect();
        fixtures.push((
            name.to_owned(),
            base64::engine::general_purpose::STANDARD.decode(encoded)?,
        ));
    }
    fixtures.sort();
    Ok(fixtures)
}

#[test]
fn converting_in_place_gives_the_image_of_the_one_step_decode() -> TestResult {
    let (mut compared, mut turned, mut with_gain_map) = (0, 0, 0);
    for (name, bytes) in fixtures()? {
        let extension = Path::new(&name)
            .extension()
            .and_then(|extension| extension.to_str());
        let Ok(expected) = decode_working_named(&bytes, extension, Limits::default()) else {
            assert!(
                decode_staged(bytes.clone(), extension, Limits::default())
                    .and_then(media_decode::Staged::finish)
                    .is_err(),
                "{name}: the staged decode must fail where the one-step decode does"
            );
            continue;
        };
        // The staged image takes the file.
        let staged = decode_staged(bytes, extension, Limits::default())?;
        assert_eq!(staged.pixel_samples()?, expected.pixels().len(), "{name}");
        assert_eq!(
            staged.gain_map_samples(),
            expected.gain_map().map_or(0, |map| map.samples().len()),
            "{name}"
        );
        // A buffer full of something else: every sample must be written.
        let mut pixels = vec![f16::from_f32(-7.0); staged.pixel_samples()?];
        let converted = staged.convert_into(&mut pixels)?;
        assert_eq!(
            (converted.width, converted.height),
            (expected.width(), expected.height()),
            "{name}"
        );
        assert!(pixels == expected.pixels(), "{name}: the pixels differ");
        assert_eq!(&converted.encoding, expected.source(), "{name}");
        assert_eq!(&converted.working, expected.working(), "{name}");
        assert_eq!(converted.gain_map.as_ref(), expected.gain_map(), "{name}");
        compared += 1;
        turned += usize::from(name.contains("irot"));
        with_gain_map += usize::from(converted.gain_map.is_some());
    }
    assert!(compared >= 25, "only {compared} fixtures were compared");
    assert!(
        turned >= 1,
        "no turned fixture was compared: the turned path is not covered"
    );
    assert!(with_gain_map >= 2, "only {with_gain_map} gain maps were compared");
    Ok(())
}

#[test]
fn a_buffer_of_another_size_is_refused() -> TestResult {
    let (_, bytes) = fixtures()?
        .into_iter()
        .find(|(name, _)| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("psd"))
        })
        .ok_or("a PSD fixture")?;
    for wrong in [0_usize, 1, 4096 - 4, 4096 + 4] {
        let staged = decode_staged(bytes.clone(), Some("psd"), Limits::default())?;
        if staged.pixel_samples()? == wrong {
            continue;
        }
        let mut pixels = vec![f16::ZERO; wrong];
        assert!(
            matches!(staged.convert_into(&mut pixels), Err(DecodeError::Layout(_))),
            "{wrong} samples"
        );
    }
    Ok(())
}

/// Stages `bytes`, converts them into a buffer full of something else, and checks that the image is the one-step
/// decode's, bit for bit. Returns its size.
fn assert_staged_is_whole(bytes: Vec<u8>, label: &str) -> Result<(u32, u32), Box<dyn Error>> {
    let expected = decode_working_named(&bytes, None, Limits::default())?;
    let staged = decode_staged(bytes, None, Limits::default())?;
    let mut pixels = vec![f16::from_f32(-7.0); staged.pixel_samples()?];
    let converted = staged.convert_into(&mut pixels)?;
    assert_eq!(
        (converted.width, converted.height),
        (expected.width(), expected.height()),
        "{label}"
    );
    assert!(pixels == expected.pixels(), "{label}: the pixels differ");
    assert_eq!(&converted.working, expected.working(), "{label}");
    assert_eq!(&converted.encoding, expected.source(), "{label}");
    Ok((converted.width, converted.height))
}

/// Larger than one band of a megapixel, with a last band that is not full.
const LARGE: (u32, u32) = (1100, 1000);
/// Small enough for every layout to be compared quickly.
const SMALL: (u32, u32) = (160, 120);

#[allow(
    clippy::cast_possible_truncation,
    reason = "a test pattern, wrapped on purpose"
)]
const fn pattern(x: u32, y: u32, channel: u32) -> u16 {
    (x * 7 + y * 13 + channel * 101) as u16
}

/// Test patterns at 8 and 16 bits, with and without colour and alpha.
fn integer_patterns((width, height): (u32, u32)) -> Vec<image::DynamicImage> {
    use image::{DynamicImage, ImageBuffer};
    vec![
        DynamicImage::ImageLuma8(ImageBuffer::from_fn(width, height, |x, y| {
            image::Luma([pattern(x, y, 0).to_le_bytes()[0]])
        })),
        DynamicImage::ImageLumaA8(ImageBuffer::from_fn(width, height, |x, y| {
            image::LumaA([0, 1].map(|c| pattern(x, y, c).to_le_bytes()[0]))
        })),
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgb([0, 1, 2].map(|c| pattern(x, y, c).to_le_bytes()[0]))
        })),
        DynamicImage::ImageRgba8(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgba([0, 1, 2, 3].map(|c| pattern(x, y, c).to_le_bytes()[0]))
        })),
        DynamicImage::ImageLuma16(ImageBuffer::from_fn(width, height, |x, y| {
            image::Luma([pattern(x, y, 0).wrapping_mul(251)])
        })),
        DynamicImage::ImageRgb16(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgb([0, 1, 2].map(|c| pattern(x, y, c).wrapping_mul(251)))
        })),
        DynamicImage::ImageRgba16(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgba([0, 1, 2, 3].map(|c| pattern(x, y, c).wrapping_mul(251)))
        })),
    ]
}

/// Floats below 0, above 1 and past what a half float holds.
fn float_patterns((width, height): (u32, u32)) -> Vec<image::DynamicImage> {
    use image::{DynamicImage, ImageBuffer};
    let float = |x: u32, y: u32, c: u32| {
        let value = f32::from(pattern(x, y, c)) / 4096.0 - 2.0;
        if (x + y).is_multiple_of(97) {
            value * 9000.0
        } else {
            value
        }
    };
    vec![
        DynamicImage::ImageRgb32F(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgb([0, 1, 2].map(|c| float(x, y, c)))
        })),
        DynamicImage::ImageRgba32F(ImageBuffer::from_fn(width, height, |x, y| {
            image::Rgba([
                float(x, y, 0),
                float(x, y, 1),
                float(x, y, 2),
                float(x, y, 3).clamp(0.0, 1.0),
            ])
        })),
    ]
}

/// Encodes each image in `format` and checks that staging it gives the one-step decode's image.
fn assert_each_staged_is_whole(
    images: &[image::DynamicImage],
    format: image::ImageFormat,
    size: (u32, u32),
) -> TestResult {
    for image in images {
        let mut bytes = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut bytes), format)?;
        let label = format!("{format:?} {:?} {size:?}", image.color());
        assert_eq!(assert_staged_is_whole(bytes, &label)?, size, "{label}");
    }
    Ok(())
}

/// The patterns of `images` whose colour type is one of `kept`.
fn only(mut images: Vec<image::DynamicImage>, kept: &[image::ColorType]) -> Vec<image::DynamicImage> {
    images.retain(|image| kept.contains(&image.color()));
    images
}

/// PNG is decoded by rows when it is staged, and whole otherwise: both give the same image, at 8 and 16 bits,
/// with and without colour and alpha, and over several bands.
#[test]
fn a_png_read_by_rows_is_the_png_decoded_whole() -> TestResult {
    use image::{ColorType, ImageFormat};
    let small = integer_patterns(SMALL);
    assert_eq!(small.len(), 7);
    assert_each_staged_is_whole(&small, ImageFormat::Png, SMALL)?;
    let large = only(integer_patterns(LARGE), &[ColorType::Rgb8, ColorType::Rgba16]);
    assert_eq!(large.len(), 2);
    assert_each_staged_is_whole(&large, ImageFormat::Png, LARGE)
}

/// A PNG cut in the middle of its rows fails while it is converted, with an error and not a panic, whether it
/// is read by rows or whole.
#[test]
fn a_png_cut_in_its_rows_fails_while_it_converts() -> TestResult {
    let image = integer_patterns(SMALL).swap_remove(5);
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    bytes.truncate(bytes.len() * 3 / 5);
    assert!(decode_working_named(&bytes, None, Limits::default()).is_err());
    // The header is whole: the file is staged, and the rows fail later.
    let staged = decode_staged(bytes, None, Limits::default())?;
    let mut pixels = vec![f16::ZERO; staged.pixel_samples()?];
    assert!(staged.convert_into(&mut pixels).is_err());
    Ok(())
}

/// A TIFF in plain strips is decoded strip by strip when it is staged, and whole otherwise: both give the same
/// image for every layout read that way, and over several bands that the megabyte strips do not line up with.
#[test]
fn a_tiff_read_by_strips_is_the_tiff_decoded_whole() -> TestResult {
    use image::{ColorType, ImageFormat};
    // The `image` crate writes no grey with alpha in TIFF, and the `tiff` crate reads none as such.
    let mut small = integer_patterns(SMALL);
    small.retain(|image| image.color() != ColorType::La8);
    small.extend(float_patterns(SMALL));
    assert_eq!(small.len(), 8);
    assert_each_staged_is_whole(&small, ImageFormat::Tiff, SMALL)?;
    let mut large = only(integer_patterns(LARGE), &[ColorType::Rgb8, ColorType::Rgb16]);
    large.extend(only(float_patterns(LARGE), &[ColorType::Rgb32F]));
    assert_eq!(large.len(), 3);
    assert_each_staged_is_whole(&large, ImageFormat::Tiff, LARGE)
}

/// A 16-bit RGB TIFF written by the `tiff` crate with the given strip height, orientation and compression.
fn rgb16_tiff(
    rows_per_strip: Option<u32>,
    orientation: Option<u16>,
    compressed: bool,
) -> Result<Vec<u8>, Box<dyn Error>> {
    use tiff::encoder::{Compression, TiffEncoder, colortype::RGB16};
    use tiff::tags::{Predictor, Tag};
    let (width, height) = (311_u32, 257_u32);
    let samples: Vec<u16> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [0, 1, 2].map(|c| pattern(x, y, c).wrapping_mul(251))))
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = TiffEncoder::new(std::io::Cursor::new(&mut bytes))?;
    if compressed {
        encoder = encoder
            .with_compression(Compression::Lzw)
            .with_predictor(Predictor::Horizontal);
    }
    let mut image = encoder.new_image::<RGB16>(width, height)?;
    if let Some(rows) = rows_per_strip {
        image.rows_per_strip(rows)?;
    }
    if let Some(orientation) = orientation {
        image.encoder().write_tag(Tag::Orientation, orientation)?;
    }
    image.write_data(&samples)?;
    Ok(bytes)
}

/// Strips of one row, of a few rows that do not divide the height, one strip for the whole image, compressed
/// strips with a predictor, and every orientation a TIFF can declare: all give the one-step decode's image.
#[test]
fn tiff_strips_of_any_height_and_turned_tiffs_give_the_same_image() -> TestResult {
    let mut cases = vec![
        (Some(1), None, false),
        (Some(7), None, false),
        (Some(257), None, false),
        (Some(4000), None, true),
        (Some(7), None, true),
    ];
    cases.extend((1..=8).map(|orientation| (Some(7), Some(orientation), orientation % 2 == 0)));
    // An orientation the standard does not define is read as none.
    cases.push((None, Some(9), false));
    for (rows_per_strip, orientation, compressed) in cases {
        let label = format!("{rows_per_strip:?} rows per strip, orientation {orientation:?}, {compressed}");
        let size = assert_staged_is_whole(rgb16_tiff(rows_per_strip, orientation, compressed)?, &label)?;
        let swapped = matches!(orientation, Some(5..=8));
        assert_eq!(size, if swapped { (257, 311) } else { (311, 257) }, "{label}");
    }
    Ok(())
}

/// A little-endian 8-bit RGB TIFF written by hand with its directory before its strips, so that cutting the file
/// cuts strips and not the directory.
fn directory_first_tiff(width: u16, height: u16, rows_per_strip: u16) -> Vec<u8> {
    const ENTRIES: u16 = 9;
    let strips = u32::from(height.div_ceil(rows_per_strip));
    let bits_at = 8 + 2 + u32::from(ENTRIES) * 12 + 4;
    let offsets_at = bits_at + 6;
    let counts_at = offsets_at + 4 * strips;
    let data_at = counts_at + 4 * strips;
    let strip_bytes = |strip: u32| {
        let rows = u32::from(rows_per_strip).min(u32::from(height) - strip * u32::from(rows_per_strip));
        rows * u32::from(width) * 3
    };
    let (short, long) = (3_u16, 4_u16);
    let entries: [(u16, u16, u32, u32); ENTRIES as usize] = [
        (256, short, 1, u32::from(width)),
        (257, short, 1, u32::from(height)),
        (258, short, 3, bits_at),
        (259, short, 1, 1),
        (262, short, 1, 2),
        (273, long, strips, offsets_at),
        (277, short, 1, 3),
        (278, short, 1, u32::from(rows_per_strip)),
        (279, long, strips, counts_at),
    ];
    let mut tiff = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
    tiff.extend_from_slice(&ENTRIES.to_le_bytes());
    for (tag, kind, count, value) in entries {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    tiff.extend_from_slice(&[8, 0, 8, 0, 8, 0]);
    let mut offset = data_at;
    for strip in 0..strips {
        tiff.extend_from_slice(&offset.to_le_bytes());
        offset += strip_bytes(strip);
    }
    for strip in 0..strips {
        tiff.extend_from_slice(&strip_bytes(strip).to_le_bytes());
    }
    for y in 0..u32::from(height) {
        for x in 0..u32::from(width) {
            tiff.extend([0, 1, 2].map(|c| pattern(x, y, c).to_le_bytes()[0]));
        }
    }
    tiff
}

/// A TIFF cut in the middle of its strips is staged, since its directory is whole, and fails while it is
/// converted, with an error and not a panic. Whole, the same file is the one-step decode's image.
#[test]
fn a_tiff_cut_in_its_strips_fails_while_it_converts() -> TestResult {
    let whole = directory_first_tiff(120, 90, 8);
    assert_eq!(
        assert_staged_is_whole(whole.clone(), "directory first")?,
        (120, 90)
    );
    let mut cut = whole;
    cut.truncate(cut.len() * 3 / 5);
    assert!(decode_working_named(&cut, None, Limits::default()).is_err());
    let staged = decode_staged(cut, None, Limits::default())?;
    let mut pixels = vec![f16::ZERO; staged.pixel_samples()?];
    assert!(staged.convert_into(&mut pixels).is_err());
    Ok(())
}

/// The CRC-32 of a PNG chunk.
fn crc(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG chunk: its length, type, data and CRC.
fn chunk(kind: [u8; 4], data: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut out = u32::try_from(data.len())?.to_be_bytes().to_vec();
    let body = [&kind[..], data].concat();
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc(&body).to_be_bytes());
    Ok(out)
}

/// `png` with an `eXIf` chunk before its pixels that declares `orientation`.
fn with_orientation(png: &[u8], orientation: u8) -> Result<Vec<u8>, Box<dyn Error>> {
    // A big-endian TIFF header and a directory of one entry: tag 0x0112, a SHORT.
    let exif = [
        &b"MM\x00\x2a\x00\x00\x00\x08"[..],
        &[0, 1],
        &[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0],
        &[0, 0, 0, 0],
    ]
    .concat();
    let pixels = png
        .windows(4)
        .position(|kind| kind == b"IDAT")
        .ok_or("a PNG with pixels")?
        - 4;
    Ok([&png[..pixels], &chunk(*b"eXIf", &exif)?, &png[pixels..]].concat())
}

/// A turned PNG is read by rows too, and each band is put in its place: every orientation gives the one-step
/// decode's image, over several bands as well.
#[test]
fn a_turned_png_read_by_rows_is_the_png_decoded_whole() -> TestResult {
    let encode = |image: &image::DynamicImage| -> Result<Vec<u8>, Box<dyn Error>> {
        let mut bytes = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)?;
        Ok(bytes)
    };
    let small = encode(&integer_patterns(SMALL).swap_remove(6))?;
    for orientation in 1..=8 {
        let size = assert_staged_is_whole(
            with_orientation(&small, orientation)?,
            &format!("orientation {orientation}"),
        )?;
        let swapped = orientation >= 5;
        assert_eq!(
            size,
            if swapped { (SMALL.1, SMALL.0) } else { SMALL },
            "orientation {orientation}"
        );
    }
    let large = encode(&integer_patterns(LARGE).swap_remove(2))?;
    assert_eq!(
        assert_staged_is_whole(with_orientation(&large, 6)?, "large")?,
        (LARGE.1, LARGE.0)
    );
    Ok(())
}

/// An Adam7 interlaced 8-bit RGB PNG of `pixel`'s colours. The `png` crate does not write one, so it is built by
/// hand: seven passes, each row with filter type 0, in one zlib stream.
fn interlaced_png(
    width: u32,
    height: u32,
    pixel: impl Fn(u32, u32) -> [u8; 3],
) -> Result<Vec<u8>, Box<dyn Error>> {
    use std::io::Write as _;
    // Adam7: the first column and row of each pass, and its steps.
    let passes = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let mut raw = Vec::new();
    for (first_x, first_y, step_x, step_y) in passes {
        if first_x >= width {
            continue;
        }
        for y in (first_y..height).step_by(step_y) {
            raw.push(0);
            for x in (first_x..width).step_by(step_x) {
                raw.extend_from_slice(&pixel(x, y));
            }
        }
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    zlib.write_all(&raw)?;
    let header = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes()[..],
        &[8, 2, 0, 0, 1],
    ]
    .concat();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(*b"IHDR", &header)?);
    png.extend(chunk(*b"IDAT", &zlib.finish()?)?);
    png.extend(chunk(*b"IEND", &[])?);
    Ok(png)
}

/// An interlaced PNG has no rows to read in order: it is staged whole, and gives the same image.
#[test]
fn an_interlaced_png_is_staged_whole() -> TestResult {
    let (width, height) = (37_u32, 23_u32);
    let colour = |x: u32, y: u32| {
        [
            x.to_le_bytes()[0] * 5,
            y.to_le_bytes()[0] * 9,
            (x + y).to_le_bytes()[0],
        ]
    };
    let bytes = interlaced_png(width, height, colour)?;
    let expected = decode_working_named(&bytes, None, Limits::default())?;
    // The hand-built file is the picture it claims to be: sRGB white-ish and black-ish corners differ.
    assert_eq!((expected.width(), expected.height()), (width, height));
    assert_ne!(expected.pixel(0, 0), expected.pixel(width - 1, height - 1));
    let staged = decode_staged(bytes, None, Limits::default())?;
    let mut pixels = vec![f16::ZERO; staged.pixel_samples()?];
    let converted = staged.convert_into(&mut pixels)?;
    assert_eq!((converted.width, converted.height), (width, height));
    assert!(pixels == expected.pixels());
    Ok(())
}
