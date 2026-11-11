//! TIFF with unsigned integer samples the `image` crate does not decode right: depths other than 1, 2, 4, 8 and 16
//! bits. It refuses 10-, 12-, 14- and 24-bit samples, and hands 32- and 64-bit ones over as floats left unnormalised
//! (a white 32-bit sample comes out at 4.3·10⁹). `tiff` 0.11.3 reads their tags but expands only whole-byte depths,
//! so the strips or tiles are decompressed (none, `PackBits`, LZW, Deflate) and unpacked here, up to 32 bits.
//!
//! Samples are unpacked as libtiff stores them. Each row starts on a byte. A depth that is a whole number of bytes
//! (24) is in the file's byte order; any other depth is a bit stream, most significant bit first, whatever the byte
//! order. `FillOrder` 2 reverses the bits of each byte before decompression, as libtiff does. libtiff refuses the
//! horizontal predictor at these depths, and so does this reader.

use std::io::{Cursor, Read};

use color_management::{Declaration, FormatDefault, resolve};
use decoded_image::SourceEncoding;
use image::metadata::Orientation;
use tiff::decoder::Decoder;
use tiff::tags::Tag;

use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits};

#[cfg(test)]
mod tests;

/// Unsigned depths the `image` crate decodes right.
const IMAGE_CRATE_DEPTHS: [u32; 5] = [1, 2, 4, 8, 16];
/// Deepest sample this reader unpacks: one 32-bit word.
const MAX_BITS: u32 = 32;

/// Whether `bytes` is a TIFF whose first image has unsigned samples of a depth only this reader unpacks.
pub fn needs_unpacking(bytes: &[u8]) -> bool {
    let Ok(mut decoder) = Decoder::new(Cursor::new(bytes)) else {
        return false;
    };
    let unsigned = decoder
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .ok()
        .flatten()
        .is_none_or(|formats| formats.iter().all(|&format| format == 1));
    let bits = decoder
        .find_tag_unsigned_vec::<u32>(Tag::BitsPerSample)
        .ok()
        .flatten()
        .and_then(|bits| bits.first().copied());
    unsigned && bits.is_some_and(|bits| !IMAGE_CRATE_DEPTHS.contains(&bits))
}

/// The first image of a TIFF that [`needs_unpacking`], with its ICC profile and orientation.
/// The size of a TIFF, from its tags: the `image` crate refuses the depths this module unpacks before it says it.
pub fn dimensions(bytes: &[u8]) -> Result<(u32, u32), DecodeError> {
    let tiff_error = |e: tiff::TiffError| DecodeError::Image(e.to_string());
    Decoder::new(Cursor::new(bytes))
        .map_err(tiff_error)?
        .dimensions()
        .map_err(tiff_error)
}

pub fn tiff(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let tiff_error = |e: tiff::TiffError| DecodeError::Tiff(e.to_string());
    let mut decoder = Decoder::new(Cursor::new(bytes)).map_err(tiff_error)?;
    let (width, height) = decoder.dimensions().map_err(tiff_error)?;
    limits.check(width, height)?;
    let layout = Layout::read(&mut decoder, width, height)?;
    let compression = decoder
        .find_tag_unsigned::<u16>(Tag::Compression)
        .map_err(tiff_error)?
        .unwrap_or(1);
    let reverse_bits = decoder
        .find_tag_unsigned::<u16>(Tag::FillOrder)
        .map_err(tiff_error)?
        == Some(2);
    let tiled = decoder.find_tag(Tag::TileWidth).map_err(tiff_error)?.is_some();
    let (offsets, counts) = if tiled {
        (Tag::TileOffsets, Tag::TileByteCounts)
    } else {
        (Tag::StripOffsets, Tag::StripByteCounts)
    };
    let offsets = decoder
        .get_tag(offsets)
        .and_then(tiff::decoder::ifd::Value::into_u64_vec);
    let counts = decoder
        .get_tag(counts)
        .and_then(tiff::decoder::ifd::Value::into_u64_vec);
    let (offsets, counts) = (offsets.map_err(tiff_error)?, counts.map_err(tiff_error)?);
    if [offsets.len(), counts.len()] != [layout.chunk_count(); 2] {
        return Err(DecodeError::Layout("TIFF chunk count does not match the image"));
    }
    let chunks = offsets.iter().zip(&counts).map(|(&offset, &count)| {
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(usize::try_from(count).ok()?)?;
        bytes.get(start..end)
    });
    let mut unpacked = Vec::with_capacity(layout.chunk_count());
    for raw in chunks {
        let raw = raw.ok_or(DecodeError::Layout("TIFF chunk outside the file"))?;
        unpacked.push(decompress(raw, compression, reverse_bits)?);
    }
    let codes = layout.codes(&unpacked)?;
    let max = layout.max();
    let samples = if layout.bits <= 16 {
        Samples::U16(
            codes
                .into_iter()
                .map(|code| {
                    let scaled =
                        (u64::from(code) * u64::from(u16::MAX) + u64::from(max) / 2) / u64::from(max);
                    u16::try_from(scaled).unwrap_or(u16::MAX)
                })
                .collect(),
        )
    } else {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a 32-bit code over its maximum fits f32 at working-space precision"
        )]
        Samples::F32(
            codes
                .into_iter()
                .map(|code| (f64::from(code) / f64::from(max)) as f32)
                .collect(),
        )
    };
    let raster = Raster::new(width, height, layout.channels(), samples)?;
    let icc = decoder
        .find_tag(Tag::IccProfile)
        .map_err(tiff_error)?
        .map(tiff::decoder::ifd::Value::into_u8_vec)
        .transpose()
        .map_err(tiff_error)?;
    let orientation = decoder
        .find_tag_unsigned::<u8>(Tag::Orientation)
        .ok()
        .flatten()
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);
    let declaration = icc
        .as_deref()
        .map_or(Declaration::Absent(FormatDefault::Srgb), Declaration::Icc);
    let resolved = resolve(declaration);
    let bits = u8::try_from(layout.bits).map_err(|_| DecodeError::Layout("TIFF depth"))?;
    let encoding = SourceEncoding::new("tiff", bits, false, resolved.signal(), None)?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation,
            gain_map: None,
        },
    ))
}

/// Where each sample of the first image sits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Layout {
    width: usize,
    height: usize,
    bits: u32,
    /// Samples per pixel, extra samples included.
    samples: usize,
    /// 1 for grey, 3 for RGB.
    colour: usize,
    /// The first extra sample is alpha: `Some(true)` when associated (premultiplied).
    alpha: Option<bool>,
    min_is_white: bool,
    /// One plane per sample rather than interleaved samples.
    planar: bool,
    little_endian: bool,
    chunk_width: usize,
    chunk_height: usize,
}

impl Layout {
    fn read(decoder: &mut Decoder<Cursor<&[u8]>>, width: u32, height: u32) -> Result<Self, DecodeError> {
        let tiff_error = |e: tiff::TiffError| DecodeError::Tiff(e.to_string());
        let mut unsigned = |tag| decoder.find_tag_unsigned::<u32>(tag).map_err(tiff_error);
        let samples = unsigned(Tag::SamplesPerPixel)?.unwrap_or(1);
        let photometric = unsigned(Tag::PhotometricInterpretation)?;
        let planar = unsigned(Tag::PlanarConfiguration)?.unwrap_or(1) == 2;
        let predictor = unsigned(Tag::Predictor)?.unwrap_or(1);
        let tile_width = unsigned(Tag::TileWidth)?;
        let tile_length = unsigned(Tag::TileLength)?;
        let rows_per_strip = unsigned(Tag::RowsPerStrip)?;
        let bits = decoder.get_tag_u32_vec(Tag::BitsPerSample).map_err(tiff_error)?;
        let extra = decoder
            .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
            .map_err(tiff_error)?
            .unwrap_or_default();
        let depth = *bits.first().ok_or(DecodeError::Layout("TIFF without a depth"))?;
        if bits.iter().any(|&b| b != depth) || depth == 0 || depth > MAX_BITS {
            return Err(DecodeError::Tiff(format!("unsupported depth {bits:?}")));
        }
        if predictor != 1 {
            return Err(DecodeError::Tiff(format!(
                "predictor {predictor} at {depth} bits"
            )));
        }
        let (colour, min_is_white) = match photometric {
            Some(0) => (1, true),
            Some(1) => (1, false),
            Some(2) => (3, false),
            other => {
                return Err(DecodeError::Tiff(format!(
                    "photometric interpretation {other:?} at {depth} bits"
                )));
            }
        };
        let samples = usize::try_from(samples).map_err(|_| DecodeError::Layout("TIFF samples"))?;
        if samples < colour {
            return Err(DecodeError::Layout("TIFF has fewer samples than colour channels"));
        }
        let alpha = match extra.first() {
            Some(1) if samples > colour => Some(true),
            Some(2) if samples > colour => Some(false),
            _ => None,
        };
        let (chunk_width, chunk_height) = match (tile_width, tile_length) {
            (Some(w), Some(h)) => (w, h),
            _ => (width, rows_per_strip.unwrap_or(height).min(height)),
        };
        let size = |value: u32| usize::try_from(value).map_err(|_| DecodeError::Layout("TIFF size"));
        if chunk_width == 0 || chunk_height == 0 {
            return Err(DecodeError::Layout("TIFF chunk without pixels"));
        }
        Ok(Self {
            width: size(width)?,
            height: size(height)?,
            bits: depth,
            samples,
            colour,
            alpha,
            min_is_white,
            planar,
            little_endian: decoder.byte_order() == tiff::tags::ByteOrder::LittleEndian,
            chunk_width: size(chunk_width)?,
            chunk_height: size(chunk_height)?,
        })
    }

    const fn channels(&self) -> usize {
        self.colour + if self.alpha.is_some() { 1 } else { 0 }
    }

    const fn planes(&self) -> usize {
        if self.planar { self.samples } else { 1 }
    }

    const fn chunks_per_plane(&self) -> usize {
        self.width.div_ceil(self.chunk_width) * self.height.div_ceil(self.chunk_height)
    }

    const fn chunk_count(&self) -> usize {
        self.planes() * self.chunks_per_plane()
    }

    /// The largest code at this depth.
    const fn max(&self) -> u32 {
        u32::MAX >> (32 - self.bits)
    }

    /// Unpacks every chunk into interleaved codes, one per output channel: grey or RGB, then alpha. Extra samples
    /// after alpha are dropped, `MinIsWhite` is inverted and associated alpha divided out.
    fn codes(&self, chunks: &[Vec<u8>]) -> Result<Vec<u32>, DecodeError> {
        let channels = self.channels();
        let max = self.max();
        let mut out = vec![0_u32; self.width * self.height * channels];
        let per_plane = self.chunks_per_plane();
        let across = self.width.div_ceil(self.chunk_width);
        let in_chunk = if self.planar { 1 } else { self.samples };
        let row_bytes = (self.chunk_width * in_chunk * self.bits as usize).div_ceil(8);
        for (index, data) in chunks.iter().enumerate() {
            let (plane, chunk) = (index / per_plane, index % per_plane);
            let x0 = chunk % across * self.chunk_width;
            let y0 = chunk / across * self.chunk_height;
            let rows = self.chunk_height.min(self.height - y0);
            let columns = self.chunk_width.min(self.width - x0);
            if data.len() < rows * row_bytes {
                return Err(DecodeError::Layout("TIFF chunk shorter than its rows"));
            }
            for (r, row) in data.chunks_exact(row_bytes).take(rows).enumerate() {
                let line = ((y0 + r) * self.width + x0) * channels;
                for column in 0..columns {
                    for s in 0..in_chunk {
                        let channel = match if self.planar { plane } else { s } {
                            k if k < self.colour => k,
                            k if k == self.colour && self.alpha.is_some() => k,
                            _ => continue,
                        };
                        out[line + column * channels + channel] =
                            read_sample(row, column * in_chunk + s, self.bits, self.little_endian);
                    }
                }
            }
        }
        if self.min_is_white || self.alpha == Some(true) {
            for pixel in out.chunks_exact_mut(channels) {
                let (colour, alpha) = pixel.split_at_mut(self.colour);
                for code in colour.iter_mut() {
                    if self.min_is_white {
                        *code = max - *code;
                    }
                    if let (Some(true), Some(&a)) = (self.alpha, alpha.first())
                        && a > 0
                    {
                        let straight = (u64::from(*code) * u64::from(max) + u64::from(a) / 2) / u64::from(a);
                        *code = u32::try_from(straight.min(u64::from(max))).unwrap_or(max);
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Reads sample `index` of a row packed at `bits` per sample.
fn read_sample(row: &[u8], index: usize, bits: u32, little_endian: bool) -> u32 {
    let start = index * bits as usize;
    if bits.is_multiple_of(8) {
        let width = bits as usize / 8;
        let bytes = &row[start / 8..start / 8 + width];
        let fold = |value: u32, &byte: &u8| (value << 8) | u32::from(byte);
        return if little_endian {
            bytes.iter().rev().fold(0, fold)
        } else {
            bytes.iter().fold(0, fold)
        };
    }
    // Five bytes hold any sample up to 32 bits, whatever its offset within the first byte.
    let first = start / 8;
    let window = (0..5).fold(0_u64, |value, i| {
        (value << 8) | u64::from(row.get(first + i).copied().unwrap_or(0))
    });
    let shift = 40 - start % 8 - bits as usize;
    #[allow(clippy::cast_possible_truncation, reason = "the mask keeps at most 32 bits")]
    let code = ((window >> shift) & (u64::MAX >> (64 - bits))) as u32;
    code
}

/// Decompresses one strip or tile.
fn decompress(raw: &[u8], compression: u16, reverse_bits: bool) -> Result<Vec<u8>, DecodeError> {
    let reversed;
    let raw = if reverse_bits {
        reversed = raw.iter().map(|byte| byte.reverse_bits()).collect::<Vec<_>>();
        reversed.as_slice()
    } else {
        raw
    };
    match compression {
        1 => Ok(raw.to_vec()),
        5 => weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
            .decode(raw)
            .map_err(|e| DecodeError::Tiff(format!("LZW: {e}"))),
        8 | 32_946 => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(raw)
                .read_to_end(&mut out)
                .map_err(|e| DecodeError::Tiff(format!("Deflate: {e}")))?;
            Ok(out)
        }
        32_773 => Ok(unpack_bits(raw)),
        other => Err(DecodeError::Tiff(format!("compression {other}"))),
    }
}

/// `PackBits` run-length decoding (TIFF 6.0, section 9).
fn unpack_bits(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() * 2);
    let mut rest = raw;
    while let Some((&header, tail)) = rest.split_first() {
        let header = i8::from_ne_bytes([header]);
        rest = match header {
            0.. => {
                let count = (usize::from(header.unsigned_abs()) + 1).min(tail.len());
                out.extend_from_slice(&tail[..count]);
                &tail[count..]
            }
            -127..=-1 => {
                let Some((&byte, tail)) = tail.split_first() else {
                    break;
                };
                out.extend(std::iter::repeat_n(byte, usize::from(header.unsigned_abs()) + 1));
                tail
            }
            i8::MIN => tail,
        };
    }
    out
}
