//! Bounded JPEG EXIF IFD1 thumbnail extraction for first-paint previews.
//!
//! This path never returns thumbnail dimensions as source metadata. A usable IFD1 JPEG is
//! scaled for the first 160 px paint; the main SOF size remains the catalogue size.

use std::io::Cursor;

pub use atlas_raw_preview_codec::MIN_USABLE_EMBEDDED_LONG_EDGE;
use image::DynamicImage;
use image::codecs::jpeg::JpegDecoder;
use image::metadata::Orientation;

/// Preview jobs at or below this edge may publish an EXIF thumbnail instead of decoding the main JPEG.
pub const FIRST_PAINT_MAX_EDGE: u16 = 160;
/// Bytes scanned from the start of a JPEG when looking for APP1/Exif and the main SOF.
pub const MAX_EXIF_SCAN_BYTES: u64 = 1024 * 1024;

const MAX_JPEG_MARKERS: usize = 256;
const MAX_IFD_ENTRIES: usize = 32;
const TIFF_ENTRY_SIZE: usize = 12;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_COMPRESSION: u16 = 0x0103;
const TAG_JPEG_OFFSET: u16 = 0x0201;
const TAG_JPEG_LENGTH: u16 = 0x0202;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;
const JPEG_COMPRESSION: u32 = 6;

#[derive(Debug)]
pub enum JpegExifThumbnail {
    Missing,
    TooSmall,
    DecodeFailed,
    Ready {
        image: DynamicImage,
        source_width: u32,
        source_height: u32,
        orientation: Orientation,
    },
}

/// Loads a usable EXIF thumbnail when the main JPEG dimensions are known.
#[must_use]
pub fn load_jpeg_exif_thumbnail(jpeg: &[u8]) -> JpegExifThumbnail {
    let Some(thumb) = jpeg_exif_thumbnail_bytes(jpeg) else {
        return JpegExifThumbnail::Missing;
    };
    let Some((thumb_width, thumb_height)) = jpeg_sof_dimensions(thumb) else {
        return JpegExifThumbnail::DecodeFailed;
    };
    let long_edge = thumb_width.max(thumb_height);
    if long_edge < MIN_USABLE_EMBEDDED_LONG_EDGE {
        return JpegExifThumbnail::TooSmall;
    }
    let Some((source_width, source_height)) = jpeg_sof_dimensions(jpeg) else {
        return JpegExifThumbnail::Missing;
    };
    let Some(image) = decode_jpeg_image(thumb) else {
        return JpegExifThumbnail::DecodeFailed;
    };
    if image.width() != thumb_width || image.height() != thumb_height {
        return JpegExifThumbnail::DecodeFailed;
    }
    JpegExifThumbnail::Ready {
        image,
        source_width,
        source_height,
        orientation: jpeg_exif_orientation(jpeg).unwrap_or(Orientation::NoTransforms),
    }
}

/// Returns a decoded usable EXIF thumbnail, or `None` to keep the full-decode path.
#[must_use]
pub fn decode_usable_jpeg_exif_thumbnail(jpeg: &[u8]) -> Option<(DynamicImage, u32, u32, Orientation)> {
    match load_jpeg_exif_thumbnail(jpeg) {
        JpegExifThumbnail::Ready {
            image,
            source_width,
            source_height,
            orientation,
        } => {
            let image = match jpeg_exif_thumbnail_bytes(jpeg) {
                Some(thumbnail) => crate::color_convert::apply_jpeg_profile_to_srgb(image, thumbnail),
                None => image,
            };
            Some((image, source_width, source_height, orientation))
        }
        JpegExifThumbnail::Missing | JpegExifThumbnail::TooSmall | JpegExifThumbnail::DecodeFailed => None,
    }
}

fn decode_jpeg_image(bytes: &[u8]) -> Option<DynamicImage> {
    let decoder = JpegDecoder::new(Cursor::new(bytes)).ok()?;
    DynamicImage::from_decoder(decoder).ok()
}

fn jpeg_exif_thumbnail_bytes(jpeg: &[u8]) -> Option<&[u8]> {
    let tiff = find_exif_tiff(jpeg)?;
    let view = TiffView::parse(tiff)?;
    let ifd1 = view.next_ifd(view.ifd0_offset)?;
    if ifd1 == 0 {
        return None;
    }
    let compression = view.tag_u32(ifd1, TAG_COMPRESSION)?;
    if compression != JPEG_COMPRESSION {
        return None;
    }
    let offset = usize::try_from(view.tag_u32(ifd1, TAG_JPEG_OFFSET)?).ok()?;
    let length = usize::try_from(view.tag_u32(ifd1, TAG_JPEG_LENGTH)?).ok()?;
    if length < 4 {
        return None;
    }
    let end = offset.checked_add(length)?;
    tiff.get(offset..end)
        .filter(|slice| slice.starts_with(b"\xff\xd8"))
}

fn jpeg_exif_orientation(jpeg: &[u8]) -> Option<Orientation> {
    let tiff = find_exif_tiff(jpeg)?;
    let view = TiffView::parse(tiff)?;
    let ifd1 = view.next_ifd(view.ifd0_offset).filter(|offset| *offset != 0);
    let value = ifd1
        .and_then(|ifd| view.tag_u32(ifd, TAG_ORIENTATION))
        .or_else(|| view.tag_u32(view.ifd0_offset, TAG_ORIENTATION))?;
    Orientation::from_exif(u8::try_from(value).ok()?)
}

fn find_exif_tiff(jpeg: &[u8]) -> Option<&[u8]> {
    if jpeg.get(..2)? != b"\xff\xd8" {
        return None;
    }
    let mut cursor = 2_usize;
    for _ in 0..MAX_JPEG_MARKERS {
        while bytes_at(jpeg, cursor)? != 0xff {
            cursor = cursor.checked_add(1)?;
        }
        while bytes_at(jpeg, cursor)? == 0xff {
            cursor = cursor.checked_add(1)?;
        }
        let marker = bytes_at(jpeg, cursor)?;
        cursor = cursor.checked_add(1)?;
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([
            bytes_at(jpeg, cursor)?,
            bytes_at(jpeg, cursor.checked_add(1)?)?,
        ]));
        if length < 2 {
            return None;
        }
        let payload = cursor.checked_add(2)?;
        let end = cursor.checked_add(length)?;
        if end > jpeg.len() {
            return None;
        }
        if marker == 0xe1 {
            let data = jpeg.get(payload..end)?;
            if let Some(tiff) = data.strip_prefix(b"Exif\0\0") {
                return Some(tiff);
            }
        }
        cursor = end;
    }
    None
}

fn jpeg_sof_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    jpeg_sof_dimensions_at(bytes, 0)
}

fn jpeg_sof_dimensions_at(bytes: &[u8], offset: usize) -> Option<(u32, u32)> {
    if bytes.get(offset..offset.checked_add(2)?)? != b"\xff\xd8" {
        return None;
    }
    let mut cursor = offset.checked_add(2)?;
    for _ in 0..MAX_JPEG_MARKERS {
        while bytes_at(bytes, cursor)? != 0xff {
            cursor = cursor.checked_add(1)?;
        }
        while bytes_at(bytes, cursor)? == 0xff {
            cursor = cursor.checked_add(1)?;
        }
        let marker = bytes_at(bytes, cursor)?;
        cursor = cursor.checked_add(1)?;
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([
            bytes_at(bytes, cursor)?,
            bytes_at(bytes, cursor.checked_add(1)?)?,
        ]));
        if length < 2 {
            return None;
        }
        let payload = cursor.checked_add(2)?;
        let end = cursor.checked_add(length)?;
        if end > bytes.len() {
            return None;
        }
        if matches!(marker, 0xc0..=0xc2) {
            let height = u32::from(u16::from_be_bytes([
                bytes_at(bytes, payload.checked_add(1)?)?,
                bytes_at(bytes, payload.checked_add(2)?)?,
            ]));
            let width = u32::from(u16::from_be_bytes([
                bytes_at(bytes, payload.checked_add(3)?)?,
                bytes_at(bytes, payload.checked_add(4)?)?,
            ]));
            return (width > 0 && height > 0).then_some((width, height));
        }
        cursor = end;
    }
    None
}

fn bytes_at(bytes: &[u8], offset: usize) -> Option<u8> {
    bytes.get(offset).copied()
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

    fn next_ifd(&self, ifd: usize) -> Option<usize> {
        let count = usize::from(self.u16(ifd)?);
        if count > MAX_IFD_ENTRIES {
            return None;
        }
        let next_offset = ifd
            .checked_add(2)?
            .checked_add(count.checked_mul(TIFF_ENTRY_SIZE)?)?;
        usize::try_from(self.u32(next_offset)?).ok()
    }

    fn tag_u32(&self, ifd: usize, tag: u16) -> Option<u32> {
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
            let field_type = self.u16(entry.checked_add(2)?)?;
            let field_count = self.u32(entry.checked_add(4)?)?;
            if field_count != 1 {
                return None;
            }
            let value_offset = entry.checked_add(8)?;
            return match field_type {
                TYPE_SHORT => Some(u32::from(self.u16(value_offset)?)),
                TYPE_LONG => self.u32(value_offset),
                _ => None,
            };
        }
        None
    }
}

#[cfg(test)]
pub fn wrap_jpeg_with_exif_thumbnail(main: &[u8], thumb: &[u8]) -> Result<Vec<u8>, &'static str> {
    if !main.starts_with(b"\xff\xd8") {
        return Err("main JPEG must start with SOI");
    }
    let jpeg_offset = 68_u32;
    let thumb_len = u32::try_from(thumb.len()).map_err(|_| "thumb too large")?;
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8_u32.to_le_bytes());
    tiff.extend_from_slice(&1_u16.to_le_bytes());
    tiff.extend_from_slice(&tiff_entry(0x0112, 3, 1, 1));
    tiff.extend_from_slice(&26_u32.to_le_bytes());
    tiff.extend_from_slice(&3_u16.to_le_bytes());
    tiff.extend_from_slice(&tiff_entry(0x0103, 3, 1, 6));
    tiff.extend_from_slice(&tiff_entry(0x0201, 4, 1, jpeg_offset));
    tiff.extend_from_slice(&tiff_entry(0x0202, 4, 1, thumb_len));
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    if tiff.len() != 68 {
        return Err("tiff layout drifted");
    }
    tiff.extend_from_slice(thumb);

    let mut app1 = Vec::from(b"Exif\0\0".as_slice());
    app1.extend_from_slice(&tiff);
    let app1_len = u16::try_from(app1.len() + 2).map_err(|_| "APP1 too large")?;
    let mut wrapped = Vec::from(b"\xff\xd8".as_slice());
    wrapped.extend_from_slice(&[0xff, 0xe1]);
    wrapped.extend_from_slice(&app1_len.to_be_bytes());
    wrapped.extend_from_slice(&app1);
    wrapped.extend_from_slice(&main[2..]);
    Ok(wrapped)
}

#[cfg(test)]
fn tiff_entry(tag: u16, field_type: u16, count: u32, value: u32) -> [u8; 12] {
    let mut entry = [0_u8; 12];
    entry[0..2].copy_from_slice(&tag.to_le_bytes());
    entry[2..4].copy_from_slice(&field_type.to_le_bytes());
    entry[4..8].copy_from_slice(&count.to_le_bytes());
    entry[8..12].copy_from_slice(&value.to_le_bytes());
    entry
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb, codecs::jpeg::JpegEncoder};

    use super::{
        JpegExifThumbnail, decode_usable_jpeg_exif_thumbnail, jpeg_sof_dimensions, load_jpeg_exif_thumbnail,
        wrap_jpeg_with_exif_thumbnail,
    };

    fn jpeg(width: u32, height: u32, color: Rgb<u8>) -> Result<Vec<u8>, image::ImageError> {
        let image = ImageBuffer::from_pixel(width, height, color);
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 95).encode_image(&image)?;
        Ok(bytes)
    }

    #[test]
    fn main_sof_skips_app1_payload_so_source_size_is_not_the_thumb() -> Result<(), Box<dyn std::error::Error>>
    {
        let main = jpeg(800, 600, Rgb([0, 0, 255]))?;
        let thumb = jpeg(320, 240, Rgb([255, 0, 0]))?;
        let wrapped = wrap_jpeg_with_exif_thumbnail(&main, &thumb)?;
        assert_eq!(jpeg_sof_dimensions(&wrapped), Some((800, 600)));
        assert_eq!(jpeg_sof_dimensions(&thumb), Some((320, 240)));
        Ok(())
    }

    #[test]
    fn usable_exif_thumbnail_keeps_main_source_dimensions() -> Result<(), Box<dyn std::error::Error>> {
        let main = jpeg(800, 600, Rgb([0, 0, 255]))?;
        let thumb = jpeg(320, 240, Rgb([255, 0, 0]))?;
        let wrapped = wrap_jpeg_with_exif_thumbnail(&main, &thumb)?;
        let JpegExifThumbnail::Ready {
            image,
            source_width,
            source_height,
            ..
        } = load_jpeg_exif_thumbnail(&wrapped)
        else {
            return Err("expected a usable EXIF thumbnail".into());
        };
        assert_eq!((source_width, source_height), (800, 600));
        assert_eq!((image.width(), image.height()), (320, 240));
        assert!(
            image
                .to_rgba8()
                .pixels()
                .all(|pixel| pixel[0] > pixel[1] && pixel[0] > pixel[2])
        );
        Ok(())
    }

    #[test]
    fn thumbnail_below_the_usable_floor_is_ignored() -> Result<(), Box<dyn std::error::Error>> {
        let main = jpeg(400, 300, Rgb([0, 0, 255]))?;
        let thumb = jpeg(80, 60, Rgb([255, 0, 0]))?;
        let wrapped = wrap_jpeg_with_exif_thumbnail(&main, &thumb)?;
        assert!(matches!(
            load_jpeg_exif_thumbnail(&wrapped),
            JpegExifThumbnail::TooSmall
        ));
        assert!(decode_usable_jpeg_exif_thumbnail(&wrapped).is_none());
        Ok(())
    }

    #[test]
    fn jpeg_without_exif_does_not_claim_an_embedded_preview() -> Result<(), Box<dyn std::error::Error>> {
        let main = jpeg(64, 48, Rgb([0, 255, 0]))?;
        assert!(matches!(
            load_jpeg_exif_thumbnail(&main),
            JpegExifThumbnail::Missing
        ));
        Ok(())
    }
}
