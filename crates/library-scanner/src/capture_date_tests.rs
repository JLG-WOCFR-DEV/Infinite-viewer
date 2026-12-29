use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
use image::{ExtendedColorType, ImageBuffer, ImageEncoder, ImageFormat, Rgb};

use super::{from_exif, from_raw, from_text, from_tiff};
use crate::{ScanOptions, scan_root, tests::JPEG_XL_FIXTURE};

/// 2024-05-01 14:03:27.250 on the camera's clock.
const TAKEN_AT_MS: i64 = 1_714_572_207_250;
const DATE_TIME: u16 = 0x0132;
const EXIF_DIRECTORY: u16 = 0x8769;
const DATE_TIME_ORIGINAL: u16 = 0x9003;
const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
const SUBSEC_TIME_ORIGINAL: u16 = 0x9291;

#[derive(Clone, Copy)]
enum Order {
    Little,
    Big,
}

impl Order {
    const fn short(self, value: u16) -> [u8; 2] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }

    const fn long(self, value: u32) -> [u8; 4] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }
}

/// A directory of text entries, to be placed at `offset`, its long texts following it.
fn text_directory(order: Order, offset: u32, texts: &[(u16, &str)]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut table = order.short(u16::try_from(texts.len())?).to_vec();
    let mut tail = Vec::new();
    let tail_at = offset + 2 + 12 * u32::try_from(texts.len())? + 4;
    for (tag, text) in texts {
        let mut value = text.as_bytes().to_vec();
        value.push(0);
        table.extend(order.short(*tag));
        table.extend(order.short(2));
        table.extend(order.long(u32::try_from(value.len())?));
        if value.len() <= 4 {
            value.resize(4, 0);
            table.extend(value);
        } else {
            table.extend(order.long(tail_at + u32::try_from(tail.len())?));
            tail.extend(value);
        }
    }
    table.extend([0; 4]);
    table.extend(tail);
    Ok(table)
}

/// An EXIF block: a first directory that points to the EXIF one, which holds `texts`.
fn exif_block(order: Order, texts: &[(u16, &str)]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut block = match order {
        Order::Little => b"II*\0".to_vec(),
        Order::Big => b"MM\0*".to_vec(),
    };
    block.extend(order.long(8));
    block.extend(order.short(1));
    block.extend(order.short(EXIF_DIRECTORY));
    block.extend(order.short(4));
    block.extend(order.long(1));
    block.extend(order.long(26));
    block.extend([0; 4]);
    block.extend(text_directory(order, 26, texts)?);
    Ok(block)
}

fn dated_block(order: Order) -> Result<Vec<u8>, Box<dyn Error>> {
    exif_block(
        order,
        &[
            (DATE_TIME_ORIGINAL, "2024:05:01 14:03:27"),
            (SUBSEC_TIME_ORIGINAL, "25"),
        ],
    )
}

/// The capture date a scan reports for the only image of `directory`.
fn scanned_date(directory: &Path) -> Result<Option<i64>, Box<dyn Error>> {
    let report = scan_root(directory, ScanOptions::default())?;
    match report.assets.as_slice() {
        [asset] => Ok(asset.captured_at_ms),
        assets => Err(format!("{} assets, issues: {:?}", assets.len(), report.issues).into()),
    }
}

#[test]
fn reads_the_date_and_the_fraction_of_a_second() {
    let date = b"2024:05:01 14:03:27";
    assert_eq!(from_text(date, None), Some(1_714_572_207_000));
    for (fraction, milliseconds) in [("2", 200), ("25", 250), ("257", 257), ("257999", 257), ("  ", 0)] {
        assert_eq!(
            from_text(date, Some(fraction.as_bytes())),
            Some(1_714_572_207_000 + milliseconds),
            "{fraction:?}"
        );
    }
    assert_eq!(from_text(b"2024:02:29 00:00:00", None), Some(1_709_164_800_000));
    assert_eq!(from_text(b"1969:12:31 23:59:59", None), Some(-1_000));
    assert_eq!(from_text(b"1900:03:01 00:00:00", None), Some(-2_203_891_200_000));
}

#[test]
fn refuses_dates_that_do_not_exist() {
    for date in [
        "",
        "0000:00:00 00:00:00",
        "    :  :     :  :  ",
        "2023:02:29 00:00:00",
        "1900:02:29 00:00:00",
        "2024:13:01 00:00:00",
        "2024:04:31 00:00:00",
        "2024:05:01 24:00:00",
        "2024:05:01 14:60:00",
        "2024:05:01 14:03",
        "2024-05-01T14:03:27",
        "+024:05:01 14:03:27",
    ] {
        assert_eq!(from_text(date.as_bytes(), None), None, "{date:?}");
    }
}

#[test]
fn reads_both_byte_orders_with_or_without_the_prefix() -> Result<(), Box<dyn Error>> {
    for order in [Order::Little, Order::Big] {
        let block = dated_block(order)?;
        assert_eq!(from_exif(&block), Some(TAKEN_AT_MS));
        assert_eq!(
            from_exif(&[b"Exif\0\0".as_slice(), &block].concat()),
            Some(TAKEN_AT_MS)
        );
    }
    Ok(())
}

#[test]
fn a_recorded_time_zone_does_not_move_the_photo() -> Result<(), Box<dyn Error>> {
    let phone = exif_block(
        Order::Big,
        &[
            (DATE_TIME_ORIGINAL, "2024:05:01 14:03:27"),
            (OFFSET_TIME_ORIGINAL, "+02:00"),
        ],
    )?;
    let camera = exif_block(Order::Little, &[(DATE_TIME_ORIGINAL, "2024:05:01 14:03:27")])?;
    assert_eq!(from_exif(&phone), Some(1_714_572_207_000));
    assert_eq!(from_exif(&phone), from_exif(&camera));
    Ok(())
}

#[test]
fn an_edit_date_is_not_a_capture_date() -> Result<(), Box<dyn Error>> {
    let mut edited = b"II*\0\x08\0\0\0".to_vec();
    edited.extend(text_directory(
        Order::Little,
        8,
        &[(DATE_TIME, "2024:05:01 14:03:27")],
    )?);
    assert_eq!(from_exif(&edited), None);
    Ok(())
}

#[test]
fn damaged_blocks_are_missing_dates() -> Result<(), Box<dyn Error>> {
    let block = dated_block(Order::Little)?;
    for length in 0..block.len() {
        // The fraction comes last, so a cut can lose it and keep the date. It never yields another date.
        let date = from_exif(&block[..length]);
        assert!(
            date.is_none_or(|date| date == TAKEN_AT_MS),
            "{length} bytes gave {date:?}"
        );
    }
    // A first directory at the end of the address space, and one that points to itself.
    assert_eq!(from_exif(b"II*\0\xff\xff\xff\xff"), None);
    let mut looping = block;
    looping[18..22].copy_from_slice(&8_u32.to_le_bytes());
    assert_eq!(from_exif(&looping), None);
    Ok(())
}

#[test]
fn reads_the_layouts_of_camera_raw_files() -> Result<(), Box<dyn Error>> {
    let block = dated_block(Order::Little)?;
    assert_eq!(from_raw(&block), Some(TAKEN_AT_MS));
    for magic in [b"RO", b"RS", b"U\0"] {
        let mut variant = block.clone();
        variant[2..4].copy_from_slice(magic);
        assert_eq!(from_raw(&variant), Some(TAKEN_AT_MS), "{magic:?}");
    }

    // Canon CR3: the box holds the EXIF directory itself.
    let mut canon = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom\0\0\0\x99CMT2II*\0\x08\0\0\0".to_vec();
    canon.extend(text_directory(
        Order::Little,
        8,
        &[
            (DATE_TIME_ORIGINAL, "2024:05:01 14:03:27"),
            (SUBSEC_TIME_ORIGINAL, "25"),
        ],
    )?);
    assert_eq!(from_raw(&canon), Some(TAKEN_AT_MS));

    // Fujifilm RAF: an embedded JPEG carries the EXIF block.
    let jpeg = jpeg_with(&block)?;
    let mut fuji = b"FUJIFILMCCD-RAW ".to_vec();
    fuji.resize(84, 0);
    fuji.extend(100_u32.to_be_bytes());
    fuji.extend(u32::try_from(jpeg.len())?.to_be_bytes());
    fuji.resize(100, 0);
    fuji.extend(jpeg);
    assert_eq!(from_raw(&fuji), Some(TAKEN_AT_MS));
    fuji[84..88].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(from_raw(&fuji), None);
    Ok(())
}

const PIXELS: [u8; 8 * 8 * 3] = [120; 8 * 8 * 3];

fn jpeg_with(block: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new(&mut bytes);
    encoder.set_exif_metadata(block.to_vec())?;
    encoder.write_image(&PIXELS, 8, 8, ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

fn png_with(block: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    encoder.set_exif_metadata(block.to_vec())?;
    encoder.write_image(&PIXELS, 8, 8, ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

fn webp_with(block: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    let mut encoder = WebPEncoder::new_lossless(&mut bytes);
    encoder.set_exif_metadata(block.to_vec())?;
    encoder.write_image(&PIXELS, 8, 8, ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

/// A JPEG XL container: signature, file type, EXIF box, then the image.
fn jpeg_xl_with(block: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Vec::new();
    for (kind, payload) in [
        (b"JXL ", b"\r\n\x87\n".to_vec()),
        (b"ftyp", b"jxl \0\0\0\0jxl ".to_vec()),
        (b"Exif", [[0; 4].as_slice(), block].concat()),
        (b"jxlc", JPEG_XL_FIXTURE.to_vec()),
    ] {
        bytes.extend(u32::try_from(payload.len() + 8)?.to_be_bytes());
        bytes.extend(kind);
        bytes.extend(payload);
    }
    Ok(bytes)
}

/// A TIFF image whose first directory is copied to the end of the file, with a pointer to an EXIF directory.
fn tiff_with(texts: &[(u16, &str)]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut encoded = Cursor::new(Vec::new());
    ImageBuffer::from_pixel(8, 8, Rgb([120_u8, 120, 120])).write_to(&mut encoded, ImageFormat::Tiff)?;
    let mut bytes = encoded.into_inner();
    assert!(bytes.starts_with(b"II*\0"));
    let first = usize::try_from(u32::from_le_bytes(*bytes[4..].first_chunk().ok_or("header")?))?;
    let count = u16::from_le_bytes(*bytes[first..].first_chunk().ok_or("directory")?);
    let entries = bytes[first + 2..first + 2 + usize::from(count) * 12].to_vec();
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    let copy_at = u32::try_from(bytes.len())?;
    let exif_at = copy_at + 2 + 12 * (u32::from(count) + 1) + 4;
    bytes[4..8].copy_from_slice(&copy_at.to_le_bytes());
    bytes.extend((count + 1).to_le_bytes());
    bytes.extend(entries);
    bytes.extend(EXIF_DIRECTORY.to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(exif_at.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(text_directory(Order::Little, exif_at, texts)?);
    Ok(bytes)
}

#[test]
fn a_scan_reports_the_capture_date_of_each_format() -> Result<(), Box<dyn Error>> {
    let block = dated_block(Order::Big)?;
    let tiff = tiff_with(&[
        (DATE_TIME_ORIGINAL, "2024:05:01 14:03:27"),
        (SUBSEC_TIME_ORIGINAL, "25"),
    ])?;
    assert_eq!(from_tiff(Cursor::new(&tiff)), Some(TAKEN_AT_MS));
    for (name, bytes) in [
        ("photo.jpg", jpeg_with(&block)?),
        ("photo.png", png_with(&block)?),
        ("photo.webp", webp_with(&block)?),
        ("photo.jxl", jpeg_xl_with(&block)?),
        ("photo.tif", tiff),
    ] {
        let directory = tempfile::tempdir()?;
        fs::write(directory.path().join(name), bytes)?;
        assert_eq!(scanned_date(directory.path())?, Some(TAKEN_AT_MS), "{name}");
    }
    Ok(())
}

#[test]
fn a_photo_without_a_date_is_scanned_and_stays_undated() -> Result<(), Box<dyn Error>> {
    for block in [exif_block(Order::Little, &[])?, b"not a TIFF block".to_vec()] {
        let directory = tempfile::tempdir()?;
        fs::write(directory.path().join("photo.jpg"), jpeg_with(&block)?)?;
        assert_eq!(scanned_date(directory.path())?, None);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn a_scan_reports_the_capture_date_of_a_heic_photo() -> Result<(), Box<dyn Error>> {
    use imageio::{ImageDestination, ImageSource, MutableProperties};

    let directory = tempfile::tempdir()?;
    let source = tempfile::tempdir()?;
    let source_path = source.path().join("source.jpg");
    fs::write(&source_path, jpeg_with(&dated_block(Order::Big)?)?)?;
    let mut exif = MutableProperties::new()?;
    exif.set_string("DateTimeOriginal", "2024:05:01 14:03:27")?;
    exif.set_string("SubsecTimeOriginal", "25")?;
    let mut properties = MutableProperties::new()?;
    properties.set_dictionary("{Exif}", &exif.freeze()?)?;
    let mut destination = ImageDestination::to_path(directory.path().join("photo.heic"), "public.heic", 1)?;
    destination.add_image_from_source(
        &ImageSource::from_path(&source_path)?,
        0,
        Some(&properties.freeze()?),
    )?;
    destination.finalize()?;
    assert_eq!(scanned_date(directory.path())?, Some(TAKEN_AT_MS));
    Ok(())
}
