//! When a photo was taken, read from its EXIF block.
//!
//! The result is the camera's own clock reading, written as if it were UTC, in Unix milliseconds. Most cameras
//! record no time zone, and a file does not say which one is missing. Applying the zone only where it exists would
//! put a phone and a camera used side by side hours apart, so it is never applied: all dates share one scale.
//!
//! Only `DateTimeOriginal` counts. The neighbouring `DateTime` changes each time an editor saves the file, so a
//! photo that carries nothing else has no capture date. Nothing here fails: an unreadable block is a missing date.

use std::io::{Cursor, Read, Seek, SeekFrom};

use image::ImageDecoder;
use image::codecs::jpeg::JpegDecoder;

const TAG_EXIF_DIRECTORY: u16 = 0x8769;
const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
const TAG_SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
const TYPE_ASCII: u16 = 2;
const TYPE_LONG: u16 = 4;
const MAX_DIRECTORY_ENTRIES: u16 = 1_024;
const MAX_TEXT_BYTES: u32 = 64;
const ENTRY_BYTES: usize = 12;

const EXIF_PREFIX: &[u8] = b"Exif\0\0";
const FUJI_MAGIC: &[u8] = b"FUJIFILMCCD-RAW ";
const FUJI_PREVIEW_OFFSET_AT: usize = 84;
const FUJI_PREVIEW_LENGTH_AT: usize = 88;
/// Canon's CR3 is a box file whose `CMT2` box, near the start, holds the EXIF directory.
const CANON_EXIF_BOX: &[u8] = b"CMT2";
const CANON_SEARCH_BYTES: usize = 64 * 1_024;

/// Reads an EXIF block as image decoders return it, with or without its `Exif` prefix.
pub fn from_exif(block: &[u8]) -> Option<i64> {
    from_tiff(Cursor::new(block.strip_prefix(EXIF_PREFIX).unwrap_or(block)))
}

/// Reads a camera RAW file: TIFF-like for most makers, a box file for CR3, an embedded JPEG for RAF.
pub fn from_raw(bytes: &[u8]) -> Option<i64> {
    if bytes.starts_with(FUJI_MAGIC) {
        let start = big_endian_usize(bytes, FUJI_PREVIEW_OFFSET_AT)?;
        let end = start.checked_add(big_endian_usize(bytes, FUJI_PREVIEW_LENGTH_AT)?)?;
        let mut preview = JpegDecoder::new(Cursor::new(bytes.get(start..end)?)).ok()?;
        return from_exif(&preview.exif_metadata().ok()??);
    }
    if bytes.get(4..8) == Some(b"ftyp") {
        let head = bytes.get(..CANON_SEARCH_BYTES).unwrap_or(bytes);
        let found = head
            .windows(CANON_EXIF_BOX.len())
            .position(|window| window == CANON_EXIF_BOX)?;
        return from_exif(bytes.get(found.checked_add(CANON_EXIF_BOX.len())?..)?);
    }
    from_tiff(Cursor::new(bytes))
}

/// Reads a TIFF structure, following only the directories it needs.
pub fn from_tiff(source: impl Read + Seek) -> Option<i64> {
    let mut tiff = Tiff::open(source)?;
    let first = tiff.directory(4)?;
    // Canon's box starts directly at the EXIF directory. Everyone else points to it from the first one.
    let exif = match first.iter().find(|entry| entry.tag == TAG_EXIF_DIRECTORY) {
        Some(pointer) if pointer.kind == TYPE_LONG => tiff.directory_at(tiff.long(pointer.value))?,
        Some(_) => return None,
        None => first,
    };
    let date = tiff.text(&exif, TAG_DATE_TIME_ORIGINAL)?;
    let fraction = tiff.text(&exif, TAG_SUBSEC_TIME_ORIGINAL);
    from_text(&date, fraction.as_deref())
}

/// Reads the EXIF text form `2024:05:01 14:03:27`, and the digits after the decimal point of the seconds.
pub fn from_text(date: &[u8], fraction: Option<&[u8]>) -> Option<i64> {
    let separated = [(4, b':'), (7, b':'), (10, b' '), (13, b':'), (16, b':')]
        .iter()
        .all(|(at, separator)| date.get(*at) == Some(separator));
    if !separated {
        return None;
    }
    let (year, month, day) = (number(date, 0, 4)?, number(date, 5, 2)?, number(date, 8, 2)?);
    let (hour, minute, second) = (number(date, 11, 2)?, number(date, 14, 2)?, number(date, 17, 2)?);
    // Cameras whose clock was never set write zeros.
    if year == 0 || !(1..=12).contains(&month) || !(1..=days_in_month(year, month)).contains(&day) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let seconds = ((days_since_epoch(year, month, day) * 24 + hour) * 60 + minute) * 60 + second;
    Some(seconds * 1_000 + fraction.map_or(0, milliseconds))
}

fn number(text: &[u8], start: usize, length: usize) -> Option<i64> {
    text.get(start..start.checked_add(length)?)?
        .iter()
        .try_fold(0, |value, byte| {
            byte.is_ascii_digit().then(|| value * 10 + i64::from(byte - b'0'))
        })
}

fn milliseconds(fraction: &[u8]) -> i64 {
    fraction
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .zip([100, 10, 1])
        .map(|(byte, unit)| i64::from(byte - b'0') * unit)
        .sum()
}

const fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 in the Gregorian calendar, for a year from 1 on.
fn days_since_epoch(year: i64, month: i64, day: i64) -> i64 {
    const DAYS_BEFORE_1970: i64 = 719_162;
    let past_years = year - 1;
    let leap_days = past_years / 4 - past_years / 100 + past_years / 400;
    let past_months = (1..month).map(|past| days_in_month(year, past)).sum::<i64>();
    past_years * 365 + leap_days + past_months + day - 1 - DAYS_BEFORE_1970
}

fn big_endian_usize(bytes: &[u8], at: usize) -> Option<usize> {
    let field = bytes.get(at..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_be_bytes(*field)).ok()
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    value: [u8; 4],
}

struct Tiff<R> {
    source: R,
    little_endian: bool,
}

impl<R: Read + Seek> Tiff<R> {
    fn open(mut source: R) -> Option<Self> {
        let [first, second, magic @ ..] = read_at::<4>(&mut source, 0)?;
        let little_endian = match (first, second) {
            (b'I', b'I') => true,
            (b'M', b'M') => false,
            _ => return None,
        };
        let tiff = Self {
            source,
            little_endian,
        };
        // Plain TIFF, then the variants of Olympus (two) and Panasonic.
        matches!(tiff.short(magic), 42 | 0x4f52 | 0x5352 | 0x55).then_some(tiff)
    }

    const fn short(&self, bytes: [u8; 2]) -> u16 {
        if self.little_endian {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    const fn long(&self, bytes: [u8; 4]) -> u32 {
        if self.little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }

    /// The directory whose offset is stored at `pointer_at`.
    fn directory(&mut self, pointer_at: u32) -> Option<Vec<Entry>> {
        let offset = read_at::<4>(&mut self.source, pointer_at)?;
        self.directory_at(self.long(offset))
    }

    fn directory_at(&mut self, offset: u32) -> Option<Vec<Entry>> {
        let count = read_at::<2>(&mut self.source, offset)?;
        let count = self.short(count);
        if count > MAX_DIRECTORY_ENTRIES {
            return None;
        }
        let mut table = vec![0; usize::from(count) * ENTRY_BYTES];
        self.source.read_exact(&mut table).ok()?;
        let entries = table.as_chunks::<ENTRY_BYTES>().0.iter();
        Some(
            entries
                .map(|&[t0, t1, k0, k1, c0, c1, c2, c3, value @ ..]| Entry {
                    tag: self.short([t0, t1]),
                    kind: self.short([k0, k1]),
                    count: self.long([c0, c1, c2, c3]),
                    value,
                })
                .collect(),
        )
    }

    fn text(&mut self, directory: &[Entry], tag: u16) -> Option<Vec<u8>> {
        let entry = directory
            .iter()
            .find(|entry| entry.tag == tag && entry.kind == TYPE_ASCII)?;
        if entry.count > MAX_TEXT_BYTES {
            return None;
        }
        let length = usize::try_from(entry.count).ok()?;
        if let Some(inline) = entry.value.get(..length) {
            return Some(inline.to_vec());
        }
        let mut text = vec![0; length];
        self.source
            .seek(SeekFrom::Start(u64::from(self.long(entry.value))))
            .ok()?;
        self.source.read_exact(&mut text).ok()?;
        Some(text)
    }
}

fn read_at<const N: usize>(source: &mut (impl Read + Seek), offset: u32) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    source.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    source.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
#[path = "capture_date_tests.rs"]
mod tests;
