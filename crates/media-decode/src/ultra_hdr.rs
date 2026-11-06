//! Gain maps in JPEG: Ultra HDR, ISO 21496-1 and Apple's.
//!
//! The Multi-Picture Format index (APP2 `MPF`) of the primary image locates the secondary JPEG, which is the gain
//! map. Its own segments carry the metadata: an ISO 21496-1 APP2 segment first, then the XMP `hdrgm` properties, then
//! Apple's, whose earliest version keeps its headroom in the primary image's maker note.

use std::io::Cursor;

use atlas_color_core::primaries::Primaries;
use color_management::{Declaration, resolve};
use decoded_image::{GainMap, GainMapMetadata, f16};
use image::{DynamicImage, ImageFormat, ImageReader};

use crate::gain_map::{
    apple_encoded, apple_maker_headroom, apple_metadata, apple_xmp_headroom, hdrgm_metadata,
    is_apple_gain_map, iso_metadata,
};
use crate::{DecodeError, Limits};

const XMP_NAMESPACE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ISO_NAMESPACE: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";
const ICC_NAMESPACE: &[u8] = b"ICC_PROFILE\0";
const MPF_NAMESPACE: &[u8] = b"MPF\0";
const EXIF_NAMESPACE: &[u8] = b"Exif\0\0";
const APP1: u8 = 0xe1;
const APP2: u8 = 0xe2;
/// Start of scan: the header segments end here.
const SOS: u8 = 0xda;
/// The `MPEntry` tag of a Multi-Picture index, and the size of one entry.
const MP_ENTRY: u16 = 0xb002;
const MP_ENTRY_SIZE: usize = 16;

/// The header segments of a JPEG: marker and payload, up to the start of scan.
fn segments(jpeg: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8]).unwrap_or_default();
    std::iter::from_fn(move || {
        let (&[0xff, marker], tail) = rest.split_first_chunk::<2>()? else {
            return None;
        };
        if marker == SOS {
            return None;
        }
        let (length, _) = tail.split_first_chunk::<2>()?;
        let length = usize::from(u16::from_be_bytes(*length));
        let payload = tail.get(2..length)?;
        rest = tail.get(length..)?;
        Some((marker, payload))
    })
}

fn segment<'a>(jpeg: &'a [u8], marker: u8, namespace: &[u8]) -> Option<&'a [u8]> {
    segments(jpeg)
        .filter(|(found, _)| *found == marker)
        .find_map(|(_, payload)| payload.strip_prefix(namespace))
}

/// The byte range of the second image in a Multi-Picture index. Offsets count from the index's TIFF header.
fn second_image(jpeg: &[u8]) -> Option<std::ops::Range<usize>> {
    let tiff = segment(jpeg, APP2, MPF_NAMESPACE)?;
    let start = tiff.as_ptr() as usize - jpeg.as_ptr() as usize;
    let little = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let bytes = *tiff.get(at..at + 2)?.first_chunk::<2>()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let u32_at = |at: usize| -> Option<usize> {
        let bytes = *tiff.get(at..at + 4)?.first_chunk::<4>()?;
        usize::try_from(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
        .ok()
    };
    let directory = u32_at(4)?;
    let count = usize::from(u16_at(directory)?);
    let entries = (0..count).find_map(|index| {
        let entry = directory + 2 + index * 12;
        (u16_at(entry)? == MP_ENTRY).then(|| u32_at(entry + 8))?
    })?;
    let (size, offset) = (
        u32_at(entries + MP_ENTRY_SIZE + 4)?,
        u32_at(entries + MP_ENTRY_SIZE + 8)?,
    );
    let first = start.checked_add(offset)?;
    let range = first..first.checked_add(size)?;
    jpeg.get(range.clone())?
        .starts_with(&[0xff, 0xd8])
        .then_some(range)
}

/// Tags 33 and 48 of an Apple maker note, in the primary image's Exif segment.
fn apple_maker_tags(jpeg: &[u8]) -> Option<(f64, f64)> {
    const SIGNATURE: &[u8] = b"Apple iOS\0\0\x01MM";
    let exif = segment(jpeg, APP1, EXIF_NAMESPACE)?;
    let note = exif
        .windows(SIGNATURE.len())
        .position(|window| window == SIGNATURE)?;
    let maker = exif.get(note..)?;
    let u16_at = |at: usize| Some(u16::from_be_bytes(*maker.get(at..)?.first_chunk()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(*maker.get(at..)?.first_chunk()?));
    let directory = SIGNATURE.len();
    let rational = |tag: u16| -> Option<f64> {
        let count = usize::from(u16_at(directory)?);
        let entry = (0..count)
            .map(|index| directory + 2 + index * 12)
            .find(|&entry| u16_at(entry) == Some(tag))?;
        let offset = usize::try_from(u32_at(entry + 8)?).ok()?;
        let numerator = f64::from(u32_at(offset)?.cast_signed());
        let denominator = f64::from(u32_at(offset + 4)?.cast_signed());
        (denominator != 0.0).then(|| numerator / denominator)
    };
    Some((rational(33)?, rational(48)?))
}

/// The gain map of a JPEG, when it has one that can be read. `base` holds the primaries of the base rendition.
pub fn gain_map(bytes: &[u8], base: Primaries, limits: Limits) -> Option<GainMap> {
    let map = bytes.get(second_image(bytes)?)?;
    let xmp = segment(map, APP1, XMP_NAMESPACE)
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    let apple = is_apple_gain_map(&xmp).then(|| {
        apple_xmp_headroom(&xmp).or_else(|| {
            let (tag33, tag48) = apple_maker_tags(bytes)?;
            Some(apple_maker_headroom(tag33, tag48))
        })
    });
    let metadata = match &apple {
        Some(headroom) => apple_metadata((*headroom)?)?,
        None => segment(map, APP2, ISO_NAMESPACE)
            .and_then(iso_metadata)
            .or_else(|| hdrgm_metadata(&xmp))?,
    };
    let (width, height, channels, mut samples) = samples(map, limits).ok()?;
    if let Some(Some(headroom)) = apple {
        for sample in &mut samples {
            *sample = apple_encoded(*sample, headroom);
        }
    }
    let primaries = application_primaries(map, &metadata, base);
    let samples: Vec<f16> = samples.iter().copied().map(f16::from_f64).collect();
    GainMap::new(width, height, channels, samples, metadata, primaries).ok()
}

/// The base's primaries, or the alternate's, which the gain map JPEG's own ICC profile names.
fn application_primaries(map: &[u8], metadata: &GainMapMetadata, base: Primaries) -> Primaries {
    if metadata.use_base_color_space() {
        return base;
    }
    // One ICC chunk holds up to 64 KiB, more than a matrix profile needs: 2 header bytes follow the namespace.
    segment(map, APP2, ICC_NAMESPACE)
        .and_then(|chunk| chunk.get(2..))
        .and_then(|profile| resolve(Declaration::Icc(profile)).primaries())
        .unwrap_or(base)
}

/// The gain map JPEG's samples in [0, 1], before any colour management: they are not colours.
fn samples(map: &[u8], limits: Limits) -> Result<(u32, u32, u8, Vec<f64>), DecodeError> {
    let image_error = |e: image::ImageError| DecodeError::Image(e.to_string());
    let mut reader = ImageReader::new(Cursor::new(map));
    reader.set_format(ImageFormat::Jpeg);
    let (width, height) = reader.into_dimensions().map_err(image_error)?;
    limits.check(width, height)?;
    let mut reader = ImageReader::new(Cursor::new(map));
    reader.set_format(ImageFormat::Jpeg);
    let (channels, bytes) = match reader.decode().map_err(image_error)? {
        DynamicImage::ImageLuma8(buffer) => (1, buffer.into_raw()),
        other => (3, other.into_rgb8().into_raw()),
    };
    let samples = bytes.iter().map(|&value| f64::from(value) / 255.0).collect();
    Ok((width, height, channels, samples))
}

#[cfg(test)]
mod tests;
