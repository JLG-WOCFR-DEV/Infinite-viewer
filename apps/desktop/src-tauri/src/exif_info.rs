//! Capture metadata from JPEG APP1 / TIFF EXIF. Never includes filesystem paths.

const MAX_JPEG_MARKERS: usize = 256;
const MAX_IFD_ENTRIES: usize = 128;
const MAX_ASCII_BYTES: u32 = 256;
const TIFF_ENTRY_SIZE: usize = 12;
const TYPE_ASCII: u16 = 2;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;
const TYPE_RATIONAL: u16 = 5;
const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_DATETIME: u16 = 0x0132;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_EXPOSURE: u16 = 0x829A;
const TAG_FNUMBER: u16 = 0x829D;
const TAG_ISO: u16 = 0x8827;
const TAG_SENSITIVITY: u16 = 0x8830;
const TAG_DATETIME_ORIGINAL: u16 = 0x9003;
const TAG_FOCAL_LENGTH: u16 = 0x920A;
const TAG_COLOR_SPACE: u16 = 0xA001;
const TAG_FOCAL_35: u16 = 0xA405;
const TAG_LENS_MODEL: u16 = 0xA434;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptureInfo {
    pub taken_at: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub focal_length: Option<String>,
    pub aperture: Option<String>,
    pub shutter: Option<String>,
    pub iso: Option<String>,
    pub color_profile: Option<String>,
}

#[must_use]
pub fn capture_info_from_bytes(bytes: &[u8]) -> CaptureInfo {
    let Some(tiff) = tiff_payload(bytes) else {
        return CaptureInfo::default();
    };
    let Some(view) = TiffView::parse(tiff) else {
        return CaptureInfo::default();
    };
    let primary = view.ifd0_offset;
    let exif = view
        .tag_u32(primary, TAG_EXIF_IFD)
        .and_then(|offset| usize::try_from(offset).ok());
    let make = view.tag_ascii(primary, TAG_MAKE);
    let model = view.tag_ascii(primary, TAG_MODEL);
    let taken = exif
        .and_then(|ifd| view.tag_ascii(ifd, TAG_DATETIME_ORIGINAL))
        .or_else(|| view.tag_ascii(primary, TAG_DATETIME))
        .and_then(|value| normalize_exif_datetime(&value));
    let shutter = exif.and_then(|ifd| view.tag_rational(ifd, TAG_EXPOSURE).map(format_shutter));
    let aperture = exif.and_then(|ifd| view.tag_rational(ifd, TAG_FNUMBER).map(format_aperture));
    let iso = exif.and_then(|ifd| {
        view.tag_u32(ifd, TAG_ISO)
            .or_else(|| view.tag_u32(ifd, TAG_SENSITIVITY))
            .filter(|value| *value > 0)
            .map(|value| format!("ISO {value}"))
    });
    let focal_length = exif.and_then(|ifd| {
        view.tag_u32(ifd, TAG_FOCAL_35)
            .filter(|value| *value > 0)
            .map(|value| format!("{value} mm"))
            .or_else(|| view.tag_rational(ifd, TAG_FOCAL_LENGTH).map(format_focal_length))
    });
    let color_profile = exif.and_then(|ifd| view.tag_u32(ifd, TAG_COLOR_SPACE).and_then(color_profile_label));
    let lens = exif.and_then(|ifd| view.tag_ascii(ifd, TAG_LENS_MODEL));
    CaptureInfo {
        taken_at: taken,
        camera: join_camera(make.as_deref(), model.as_deref()),
        lens,
        focal_length,
        aperture,
        shutter,
        iso,
        color_profile,
    }
}

fn tiff_payload(bytes: &[u8]) -> Option<&[u8]> {
    if matches!(bytes.get(..4), Some(b"II*\0" | b"MM\0*")) {
        return Some(bytes);
    }
    find_jpeg_exif_tiff(bytes)
}

fn find_jpeg_exif_tiff(jpeg: &[u8]) -> Option<&[u8]> {
    if jpeg.get(..2)? != b"\xff\xd8" {
        return None;
    }
    let mut cursor = 2_usize;
    for _ in 0..MAX_JPEG_MARKERS {
        while *jpeg.get(cursor)? != 0xff {
            cursor = cursor.checked_add(1)?;
        }
        while *jpeg.get(cursor)? == 0xff {
            cursor = cursor.checked_add(1)?;
        }
        let marker = *jpeg.get(cursor)?;
        cursor = cursor.checked_add(1)?;
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([
            *jpeg.get(cursor)?,
            *jpeg.get(cursor.checked_add(1)?)?,
        ]));
        if length < 2 {
            return None;
        }
        let payload = cursor.checked_add(2)?;
        let end = cursor.checked_add(length)?;
        if end > jpeg.len() {
            return None;
        }
        if marker == 0xe1
            && let Some(tiff) = jpeg.get(payload..end)?.strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        cursor = end;
    }
    None
}

fn normalize_exif_datetime(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    if bytes.len() < 19 || bytes[4] != b':' || bytes[7] != b':' || bytes[10] != b' ' || bytes[13] != b':' {
        return None;
    }
    let mut normalized = String::with_capacity(19);
    normalized.push_str(&value[..4]);
    normalized.push('-');
    normalized.push_str(&value[5..7]);
    normalized.push('-');
    normalized.push_str(&value[8..10]);
    normalized.push('T');
    normalized.push_str(&value[11..19]);
    Some(normalized)
}

fn join_camera(make: Option<&str>, model: Option<&str>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) if model.starts_with(make) => Some(model.to_owned()),
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (None, Some(model)) | (Some(model), None) => Some(model.to_owned()),
        (None, None) => None,
    }
}

fn format_shutter((numerator, denominator): (u32, u32)) -> String {
    if numerator == 0 || denominator == 0 {
        return "0 s".to_owned();
    }
    if numerator == 1 {
        return format!("1/{denominator}");
    }
    if numerator < denominator {
        return format!("{numerator}/{denominator}");
    }
    if numerator % denominator == 0 {
        return format!("{} s", numerator / denominator);
    }
    format!("{numerator}/{denominator} s")
}

fn format_aperture((numerator, denominator): (u32, u32)) -> String {
    if denominator == 0 {
        return "f/0".to_owned();
    }
    if numerator % denominator == 0 {
        return format!("f/{}", numerator / denominator);
    }
    let tenths = numerator.saturating_mul(10) / denominator;
    format!("f/{}.{}", tenths / 10, tenths % 10)
}

fn format_focal_length((numerator, denominator): (u32, u32)) -> String {
    if denominator == 0 || numerator == 0 {
        return "0 mm".to_owned();
    }
    if numerator % denominator == 0 {
        return format!("{} mm", numerator / denominator);
    }
    let tenths = numerator.saturating_mul(10) / denominator;
    format!("{}.{} mm", tenths / 10, tenths % 10)
}

fn color_profile_label(value: u32) -> Option<String> {
    match value {
        1 => Some("sRGB".to_owned()),
        2 => Some("Adobe RGB".to_owned()),
        0xFFFF => Some("Non calibré".to_owned()),
        _ => None,
    }
}

struct TiffView<'a> {
    data: &'a [u8],
    le: bool,
    ifd0_offset: usize,
}

impl<'a> TiffView<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() < 8 {
            return None;
        }
        let le = match data.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        let view = Self {
            data,
            le,
            ifd0_offset: 0,
        };
        let ifd0_offset = usize::try_from(view.u32(4)?).ok()?;
        Some(Self {
            data,
            le,
            ifd0_offset,
        })
    }

    fn u16(&self, offset: usize) -> Option<u16> {
        let bytes = self.data.get(offset..offset.checked_add(2)?)?;
        Some(if self.le {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        })
    }

    fn u32(&self, offset: usize) -> Option<u32> {
        let bytes = self.data.get(offset..offset.checked_add(4)?)?;
        Some(if self.le {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    }

    fn tag_u32(&self, ifd: usize, tag: u16) -> Option<u32> {
        let (field_type, count, value_at) = self.entry(ifd, tag)?;
        if count == 0 {
            return None;
        }
        match field_type {
            TYPE_SHORT => Some(u32::from(self.u16(self.payload_offset(count, 2, value_at)?)?)),
            TYPE_LONG => self.u32(self.payload_offset(count, 4, value_at)?),
            _ => None,
        }
    }

    fn tag_ascii(&self, ifd: usize, tag: u16) -> Option<String> {
        let (field_type, count, value_at) = self.entry(ifd, tag)?;
        if field_type != TYPE_ASCII || count == 0 || count > MAX_ASCII_BYTES {
            return None;
        }
        let offset = self.payload_offset(count, 1, value_at)?;
        let bytes = self
            .data
            .get(offset..offset.checked_add(usize::try_from(count).ok()?)?)?;
        let text = std::str::from_utf8(bytes).ok()?.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    fn tag_rational(&self, ifd: usize, tag: u16) -> Option<(u32, u32)> {
        let (field_type, count, value_at) = self.entry(ifd, tag)?;
        if field_type != TYPE_RATIONAL || count == 0 {
            return None;
        }
        let offset = self.payload_offset(count, 8, value_at)?;
        Some((self.u32(offset)?, self.u32(offset.checked_add(4)?)?))
    }

    fn entry(&self, ifd: usize, tag: u16) -> Option<(u16, u32, usize)> {
        let count = usize::from(self.u16(ifd)?);
        if count == 0 || count > MAX_IFD_ENTRIES {
            return None;
        }
        for index in 0..count {
            let entry = ifd
                .checked_add(2)?
                .checked_add(index.checked_mul(TIFF_ENTRY_SIZE)?)?;
            if self.u16(entry)? != tag {
                continue;
            }
            return Some((
                self.u16(entry.checked_add(2)?)?,
                self.u32(entry.checked_add(4)?)?,
                entry.checked_add(8)?,
            ));
        }
        None
    }

    fn payload_offset(&self, count: u32, unit: u32, value_at: usize) -> Option<usize> {
        let size = count.checked_mul(unit)?;
        if size <= 4 {
            Some(value_at)
        } else {
            usize::try_from(self.u32(value_at)?).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureInfo, capture_info_from_bytes};

    #[test]
    fn empty_bytes_do_not_invent_capture_fields() {
        assert_eq!(capture_info_from_bytes(b""), CaptureInfo::default());
        assert_eq!(
            capture_info_from_bytes(b"\xff\xd8\xff\xd9"),
            CaptureInfo::default()
        );
    }

    #[test]
    fn reads_jpeg_and_tiff_capture_fields_without_a_path() -> Result<(), String> {
        let tiff = sample_exif_tiff()?;
        let from_tiff = capture_info_from_bytes(&tiff);
        assert_eq!(from_tiff.camera.as_deref(), Some("Apple iPhone 15 Pro"));
        assert_eq!(from_tiff.lens.as_deref(), Some("iPhone 15 Pro back camera"));
        assert_eq!(from_tiff.taken_at.as_deref(), Some("2024-09-15T20:30:01"));
        assert_eq!(from_tiff.aperture.as_deref(), Some("f/1.8"));
        assert_eq!(from_tiff.shutter.as_deref(), Some("1/120"));
        assert_eq!(from_tiff.iso.as_deref(), Some("ISO 64"));
        assert_eq!(from_tiff.focal_length.as_deref(), Some("24 mm"));
        assert_eq!(from_tiff.color_profile.as_deref(), Some("sRGB"));

        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let mut app1 = Vec::from(b"Exif\0\0".as_slice());
        app1.extend_from_slice(&tiff);
        let app1_len = u16::try_from(app1.len() + 2).map_err(|_| "APP1 too large")?;
        jpeg.extend_from_slice(&app1_len.to_be_bytes());
        jpeg.extend_from_slice(&app1);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(capture_info_from_bytes(&jpeg), from_tiff);
        Ok(())
    }

    fn sample_exif_tiff() -> Result<Vec<u8>, String> {
        let make = b"Apple\0";
        let model = b"iPhone 15 Pro\0";
        let captured = b"2024:09:15 20:30:01\0";
        let lens = b"iPhone 15 Pro back camera\0";
        let ifd0_count = 3_u16;
        let exif_count = 8_u16;
        let ifd0_size = 2 + 12 * usize::from(ifd0_count) + 4;
        let exif_size = 2 + 12 * usize::from(exif_count) + 4;
        let ifd0 = 8_u32;
        let exif_ifd = ifd0 + u32::try_from(ifd0_size).map_err(|_| "ifd0")?;
        let heap = exif_ifd + u32::try_from(exif_size).map_err(|_| "exif")?;
        let make_at = heap;
        let model_at = make_at + u32::try_from(make.len()).map_err(|_| "make")?;
        let captured_at = model_at + u32::try_from(model.len()).map_err(|_| "model")?;
        let lens_at = captured_at + u32::try_from(captured.len()).map_err(|_| "captured")?;
        let exposure_at = lens_at + u32::try_from(lens.len()).map_err(|_| "lens")?;
        let fnumber_at = exposure_at + 8;
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&ifd0.to_le_bytes());
        tiff.extend_from_slice(&ifd0_count.to_le_bytes());
        tiff.extend_from_slice(&entry(
            super::TAG_MAKE,
            super::TYPE_ASCII,
            ascii_count(make)?,
            make_at,
        ));
        tiff.extend_from_slice(&entry(
            super::TAG_MODEL,
            super::TYPE_ASCII,
            ascii_count(model)?,
            model_at,
        ));
        tiff.extend_from_slice(&entry(super::TAG_EXIF_IFD, super::TYPE_LONG, 1, exif_ifd));
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        tiff.extend_from_slice(&exif_count.to_le_bytes());
        tiff.extend_from_slice(&entry(super::TAG_EXPOSURE, super::TYPE_RATIONAL, 1, exposure_at));
        tiff.extend_from_slice(&entry(super::TAG_FNUMBER, super::TYPE_RATIONAL, 1, fnumber_at));
        tiff.extend_from_slice(&entry(super::TAG_ISO, super::TYPE_SHORT, 1, 64));
        tiff.extend_from_slice(&entry(
            super::TAG_DATETIME_ORIGINAL,
            super::TYPE_ASCII,
            ascii_count(captured)?,
            captured_at,
        ));
        tiff.extend_from_slice(&entry(
            super::TAG_FOCAL_LENGTH,
            super::TYPE_RATIONAL,
            1,
            fnumber_at,
        ));
        tiff.extend_from_slice(&entry(super::TAG_COLOR_SPACE, super::TYPE_SHORT, 1, 1));
        tiff.extend_from_slice(&entry(super::TAG_FOCAL_35, super::TYPE_SHORT, 1, 24));
        tiff.extend_from_slice(&entry(
            super::TAG_LENS_MODEL,
            super::TYPE_ASCII,
            ascii_count(lens)?,
            lens_at,
        ));
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        tiff.extend_from_slice(make);
        tiff.extend_from_slice(model);
        tiff.extend_from_slice(captured);
        tiff.extend_from_slice(lens);
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&120_u32.to_le_bytes());
        tiff.extend_from_slice(&18_u32.to_le_bytes());
        tiff.extend_from_slice(&10_u32.to_le_bytes());
        Ok(tiff)
    }

    fn ascii_count(bytes: &[u8]) -> Result<u32, String> {
        u32::try_from(bytes.len()).map_err(|_| "ascii too large".to_owned())
    }

    fn entry(tag: u16, field_type: u16, count: u32, value: u32) -> [u8; 12] {
        let mut bytes = [0_u8; 12];
        bytes[0..2].copy_from_slice(&tag.to_le_bytes());
        bytes[2..4].copy_from_slice(&field_type.to_le_bytes());
        bytes[4..8].copy_from_slice(&count.to_le_bytes());
        bytes[8..12].copy_from_slice(&value.to_le_bytes());
        bytes
    }
}
