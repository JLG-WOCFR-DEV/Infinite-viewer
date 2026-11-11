//! TIFF read strip by strip (lot B2), so a large TIFF's samples are never all in memory.
//!
//! Only the layouts whose strips the `tiff` crate hands over as the `image` crate would copy them are read this
//! way: chunky strips of grey, RGB or RGBA at 8 or 16 unsigned bits, or of RGB or RGBA 32-bit floats. Anything else
//! (tiles, planes, CMYK, palettes, bilevel) keeps the whole-image path.

use std::io::{Cursor, Read, Seek};

use color_management::SampleKind;
use image::metadata::Orientation;
use tiff::ColorType;
use tiff::decoder::{ChunkType, Decoder, DecodingResult};
use tiff::tags::Tag;

use crate::raster::{RowSource, Samples, Staged};
use crate::readers::plain_source;
use crate::{DecodeError, Limits};

/// `SampleFormat` values: unsigned integers and IEEE floats.
const FORMAT_UNSIGNED: u16 = 1;
const FORMAT_FLOAT: u16 = 3;
/// `PhotometricInterpretation` values: grey with black at 0, and RGB.
const PHOTOMETRIC_BLACK_IS_ZERO: u16 = 1;
const PHOTOMETRIC_RGB: u16 = 2;
/// `PlanarConfiguration` value of samples stored pixel by pixel.
const PLANAR_CHUNKY: u16 = 1;

#[allow(clippy::needless_pass_by_value, reason = "the signature `map_err` calls")]
fn tiff_error(error: tiff::TiffError) -> DecodeError {
    DecodeError::Image(error.to_string())
}

/// Channels, bits per sample and expected photometric interpretation of a colour type read by rows.
const fn layout(color: ColorType) -> Option<(usize, u8, u16)> {
    match color {
        ColorType::Gray(bits @ (8 | 16)) => Some((1, bits, PHOTOMETRIC_BLACK_IS_ZERO)),
        ColorType::RGB(bits @ (8 | 16 | 32)) => Some((3, bits, PHOTOMETRIC_RGB)),
        ColorType::RGBA(bits @ (8 | 16 | 32)) => Some((4, bits, PHOTOMETRIC_RGB)),
        _ => None,
    }
}

/// Size, channels, depth and strip count of an image read by rows.
#[derive(Clone, Copy)]
struct Described {
    width: u32,
    height: u32,
    channels: usize,
    bits: u8,
    strips: u32,
}

/// What the first image holds, when it has a layout read by rows.
fn describe<R: Read + Seek>(decoder: &mut Decoder<R>, limits: Limits) -> Option<Described> {
    let (width, height) = decoder.dimensions().ok()?;
    limits.check(width, height).ok()?;
    let (channels, bits, photometric) = layout(decoder.colortype().ok()?)?;
    let formats = decoder.find_tag_unsigned_vec::<u16>(Tag::SampleFormat).ok()?;
    let expected = if bits == 32 { FORMAT_FLOAT } else { FORMAT_UNSIGNED };
    // Samples are unsigned integers unless the file says otherwise.
    let formats_fit = formats.map_or(expected == FORMAT_UNSIGNED, |formats| {
        formats.iter().all(|&format| format == expected)
    });
    let stored = decoder
        .find_tag_unsigned::<u16>(Tag::PhotometricInterpretation)
        .ok()?;
    let planar = decoder
        .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
        .ok()?
        .unwrap_or(PLANAR_CHUNKY);
    // An orientation tag that cannot be read fails the whole-image path too: let it say so.
    decoder.find_tag(Tag::Orientation).ok()?;
    if !formats_fit
        || stored != Some(photometric)
        || planar != PLANAR_CHUNKY
        || decoder.get_chunk_type() != ChunkType::Strip
    {
        return None;
    }
    let strips = decoder.strip_count().ok()?;
    Some(Described {
        width,
        height,
        channels,
        bits,
        strips,
    })
}

/// The `tiff` crate's limits as the `image` crate sets them for the largest source `limits` allows.
fn decoder_limits(limits: Limits, image_bytes: u64) -> tiff::decoder::Limits {
    let allowed = limits.max_pixels.saturating_mul(16);
    let intermediate = allowed.saturating_sub(image_bytes);
    let mut tiff_limits = tiff::decoder::Limits::default();
    tiff_limits.decoding_buffer_size = usize::try_from(allowed - intermediate).unwrap_or(usize::MAX);
    tiff_limits.intermediate_buffer_size = usize::try_from(intermediate).unwrap_or(usize::MAX);
    tiff_limits.ifd_value_size = tiff_limits.intermediate_buffer_size;
    tiff_limits
}

/// The rows of a TIFF, read strip by strip.
struct TiffRows {
    decoder: Decoder<Cursor<Vec<u8>>>,
    kind: SampleKind,
    row_samples: usize,
    strips: u32,
    next_strip: u32,
    /// The strip being handed over, and how many of its samples already were.
    strip: Samples,
    taken: usize,
}

impl TiffRows {
    /// Replaces the strip handed over by the next one of the file.
    fn load_strip(&mut self) -> Result<(), DecodeError> {
        if self.next_strip >= self.strips {
            return Err(DecodeError::Layout("the TIFF ends before its last row"));
        }
        let (_, rows) = self.decoder.chunk_data_dimensions(self.next_strip);
        let decoded = self.decoder.read_chunk(self.next_strip).map_err(tiff_error)?;
        let strip = match (decoded, self.kind) {
            (DecodingResult::U8(samples), SampleKind::U8) => Samples::U8(samples),
            (DecodingResult::U16(samples), SampleKind::U16) => Samples::U16(samples),
            (DecodingResult::F32(samples), SampleKind::Float) => Samples::F32(samples),
            _ => return Err(DecodeError::Layout("TIFF strip sample type")),
        };
        let expected =
            usize::try_from(rows).map_err(|_| DecodeError::Layout("strip height"))? * self.row_samples;
        if strip.len() != expected || expected == 0 {
            return Err(DecodeError::Layout("TIFF strip size"));
        }
        self.strip = strip;
        self.taken = 0;
        self.next_strip += 1;
        Ok(())
    }
}

/// Appends `source[from..from + count]` to `band`, which holds the same sample type.
fn append(band: &mut Samples, source: &Samples, from: usize, count: usize) -> Result<(), DecodeError> {
    match (band, source) {
        (Samples::U8(band), Samples::U8(source)) => band.extend_from_slice(&source[from..from + count]),
        (Samples::U16(band), Samples::U16(source)) => band.extend_from_slice(&source[from..from + count]),
        (Samples::F32(band), Samples::F32(source)) => band.extend_from_slice(&source[from..from + count]),
        _ => return Err(DecodeError::Layout("TIFF strip sample type")),
    }
    Ok(())
}

impl RowSource for TiffRows {
    fn kind(&self) -> SampleKind {
        self.kind
    }

    fn read_rows(&mut self, rows: usize) -> Result<Samples, DecodeError> {
        let wanted = rows * self.row_samples;
        let mut band = match self.kind {
            SampleKind::U8 => Samples::U8(Vec::with_capacity(wanted)),
            SampleKind::U16 => Samples::U16(Vec::with_capacity(wanted)),
            SampleKind::Float => Samples::F32(Vec::with_capacity(wanted)),
        };
        let mut missing = wanted;
        while missing > 0 {
            if self.taken == self.strip.len() {
                self.load_strip()?;
            }
            let count = missing.min(self.strip.len() - self.taken);
            append(&mut band, &self.strip, self.taken, count)?;
            self.taken += count;
            missing -= count;
        }
        Ok(band)
    }
}

/// Whether the first image of `bytes` has a layout [`staged`] reads by rows.
pub fn reads_by_rows(bytes: &[u8], limits: Limits) -> bool {
    Decoder::new(Cursor::new(bytes))
        .ok()
        .and_then(|mut decoder| describe(&mut decoder, limits))
        .is_some()
}

/// A TIFF that [`reads_by_rows`], staged for its conversion, which takes the file: its strips are decoded as they
/// are converted.
pub fn staged(bytes: Vec<u8>, limits: Limits) -> Result<Staged, DecodeError> {
    let mut decoder = Decoder::new(Cursor::new(bytes)).map_err(tiff_error)?;
    let Described {
        width,
        height,
        channels,
        bits,
        strips,
    } = describe(&mut decoder, limits).ok_or(DecodeError::Layout("this TIFF is not read by rows"))?;
    let row_samples = usize::try_from(width).map_err(|_| DecodeError::Layout("width"))? * channels;
    let image_bytes = u64::from(width) * u64::from(height) * (channels as u64) * u64::from(bits / 8);
    let mut decoder = decoder.with_limits(decoder_limits(limits, image_bytes));
    let icc = decoder.get_tag_u8_vec(Tag::IccProfile).ok();
    // As the `image` crate reads it.
    let orientation = decoder
        .find_tag(Tag::Orientation)
        .map_err(tiff_error)?
        .and_then(|value| Orientation::from_exif(u8::try_from(value.into_u16().ok()?.min(255)).ok()?))
        .unwrap_or(Orientation::NoTransforms);
    let source = plain_source("tiff", bits, bits == 32, icc.as_deref(), orientation)?;
    let kind = match bits {
        8 => SampleKind::U8,
        16 => SampleKind::U16,
        _ => SampleKind::Float,
    };
    let rows = Box::new(TiffRows {
        decoder,
        kind,
        row_samples,
        strips,
        next_strip: 0,
        strip: Samples::U8(Vec::new()),
        taken: 0,
    });
    Staged::of_rows(width, height, channels, rows, source)
}
