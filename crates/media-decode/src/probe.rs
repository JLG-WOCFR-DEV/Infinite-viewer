//! What a decode will cost, read from the file's header before any pixel is decoded (lot B1).
//!
//! The decode worker admits decodes by the memory they are expected to peak at, instead of a fixed number at once.
//! [`probe`] reads a file's format and size with each codec's own header reader, and
//! [`Probe::estimated_peak_bytes`] turns them into bytes with a factor per format.
//!
//! The factors are the peaks measured on the worker in phase 2 (P2.6, `measures-p2-6.json`: one decode of a
//! generated 24 MP and 100 MP image per format), in bytes per pixel, rounded up by about 5 %. They count the file,
//! the codec's own samples, the f16 working copy and the shared region together, as the measure did. A file that
//! compresses much worse than the generated ones costs a little more than its estimate.

use std::io::Cursor;

use image::{ImageFormat, ImageReader};
use jxl_oxide::JxlImage;

use crate::{DecodeError, Format, Limits, detect_named};

/// A file's format and size, from its header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probe {
    pub format: Format,
    /// As stored, before any orientation is applied: the pixel count is what the cost depends on.
    pub width: u32,
    pub height: u32,
    /// Bits of a sample, where the header says it and the cost depends on it.
    pub bits_per_sample: Option<u8>,
}

/// Reads the format and the size of `bytes` without decoding its pixels.
///
/// # Errors
///
/// Returns the [`DecodeError`] the decode itself would give for a file that is not recognised, whose header cannot
/// be read, or that is over `limits`.
pub fn probe(bytes: &[u8], extension: Option<&str>, limits: Limits) -> Result<Probe, DecodeError> {
    let format = detect_named(bytes, extension)?;
    let (width, height, bits_per_sample) = match format {
        Format::Png => {
            let reader = png::Decoder::new(Cursor::new(bytes))
                .read_info()
                .map_err(|e| DecodeError::Png(e.to_string()))?;
            let info = reader.info();
            (info.width, info.height, Some(info.bit_depth as u8))
        }
        Format::OpenExr => {
            let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(bytes), false)
                .map_err(|e| DecodeError::Exr(e.to_string()))?;
            let size = meta
                .headers
                .first()
                .ok_or(DecodeError::Layout("OpenEXR without a layer"))?
                .layer_size;
            (
                u32::try_from(size.width()).map_err(|_| DecodeError::Layout("OpenEXR width"))?,
                u32::try_from(size.height()).map_err(|_| DecodeError::Layout("OpenEXR height"))?,
                None,
            )
        }
        Format::Jpeg2000 => {
            let metadata = atlas_jpeg2000_codec::inspect_jpeg2000(bytes, limits.max_pixels)?;
            (metadata.width, metadata.height, Some(metadata.bit_depth))
        }
        Format::Psd => {
            let metadata = atlas_psd_codec::inspect_psd(bytes, limits.max_pixels)?;
            (metadata.width, metadata.height, u8::try_from(metadata.depth).ok())
        }
        Format::Raw(raw) => {
            let metadata = atlas_raw_preview_codec::inspect_raw_preview(bytes, raw, limits.max_pixels)?;
            (metadata.width, metadata.height, Some(8))
        }
        Format::Svg | Format::Svgz => {
            let metadata = if format == Format::Svgz {
                atlas_svg_codec::inspect_svgz(bytes, limits.max_pixels)
            } else {
                atlas_svg_codec::inspect_svg(bytes, limits.max_pixels)
            }
            .map_err(|e| DecodeError::Svg(e.to_string()))?;
            (metadata.width, metadata.height, Some(8))
        }
        Format::Heif => heif(bytes, limits)?,
        Format::Avif => {
            let (width, height) = crate::avif::dimensions(bytes)?;
            (width, height, None)
        }
        Format::JpegXl => {
            let image = JxlImage::builder()
                .read(Cursor::new(bytes))
                .map_err(|e| DecodeError::JpegXl(e.to_string()))?;
            (image.width(), image.height(), None)
        }
        Format::Image(ImageFormat::Tiff) if crate::packed_tiff::needs_unpacking(bytes) => {
            let (width, height) = crate::packed_tiff::dimensions(bytes)?;
            (width, height, None)
        }
        Format::Image(format) => {
            let mut reader = ImageReader::new(Cursor::new(bytes));
            reader.set_format(format);
            let (width, height) = reader
                .into_dimensions()
                .map_err(|e| DecodeError::Image(e.to_string()))?;
            (width, height, None)
        }
    };
    limits.check(width, height)?;
    Ok(Probe {
        format,
        width,
        height,
        bits_per_sample,
    })
}

#[cfg(target_os = "macos")]
fn heif(bytes: &[u8], _: Limits) -> Result<(u32, u32, Option<u8>), DecodeError> {
    // `ImageIO` has no header-only entry in the platform codec: the size is read from the container itself.
    let (width, height) = heif_size(bytes).ok_or(DecodeError::Layout("HEIF without ispe"))?;
    Ok((width, height, None))
}

#[cfg(not(target_os = "macos"))]
const fn heif(_: &[u8], _: Limits) -> Result<(u32, u32, Option<u8>), DecodeError> {
    Err(DecodeError::Deferred(crate::Deferred::Heif))
}

/// The largest image an HEIF container declares: the largest `ispe` property of its `meta` box.
///
/// A photo is often a grid of tiles with thumbnails beside it, each with its own `ispe`; the grid's is the largest.
/// Taking the largest can only overestimate the cost.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "HEIF is decoded on macOS only for now")
)]
fn heif_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    // Walk the top-level boxes to `meta`.
    let mut offset = 0_usize;
    let meta = loop {
        let size = usize::try_from(be32(offset)?).ok()?;
        let kind = bytes.get(offset + 4..offset + 8)?;
        let (header, size) = match size {
            // A 64-bit size follows the type.
            1 => {
                let large = bytes.get(offset + 8..offset + 16)?;
                let large = u64::from_be_bytes(large.try_into().ok()?);
                (16, usize::try_from(large).ok()?)
            }
            // The box runs to the end of the file.
            0 => (8, bytes.len() - offset),
            size => (8, size),
        };
        let end = offset.checked_add(size)?.min(bytes.len());
        if size < header {
            return None;
        }
        if kind == b"meta" {
            break bytes.get(offset + header..end)?;
        }
        offset = end;
    };
    // `ispe`: size, type, version and flags, then width and height.
    meta.windows(4)
        .enumerate()
        .filter(|(_, kind)| kind == b"ispe")
        .filter_map(|(at, _)| {
            let field = |skip: usize| {
                meta.get(at + skip..at + skip + 4)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            };
            Some((field(8)?, field(12)?))
        })
        .filter(|(width, height)| *width > 0 && *height > 0)
        .max_by_key(|(width, height)| u64::from(*width) * u64::from(*height))
}

impl Probe {
    #[must_use]
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The memory the worker is expected to peak at while it decodes this file, in bytes.
    #[must_use]
    pub fn estimated_peak_bytes(&self) -> u64 {
        self.pixels().saturating_mul(self.peak_bytes_per_pixel())
    }

    /// Measured peak per pixel, rounded up; see the module's documentation. Measured values in comments.
    #[must_use]
    pub const fn peak_bytes_per_pixel(&self) -> u64 {
        match self.format {
            // 21.9 at 8 bits, 34.0 at 16 bits.
            Format::Png => match self.bits_per_sample {
                Some(bits) if bits <= 8 => 23,
                _ => 36,
            },
            // 37.6.
            Format::OpenExr => 40,
            // 50.1 at 8 and at 16 bits.
            Format::Jpeg2000 => 53,
            // 27.3, at 24 MP only: the V1 codec refuses a larger document.
            Format::Psd => 29,
            // 20.1 for a JPEG, which an embedded preview is. An SVG is an 8-bit raster too, never measured.
            Format::Raw(_) | Format::Image(ImageFormat::Jpeg) | Format::Svg | Format::Svgz => 22,
            // 25.1.
            Format::Heif => 27,
            // 25.9.
            Format::Avif => 28,
            // 54.6.
            Format::JpegXl => 58,
            // 24.3.
            Format::Image(ImageFormat::WebP) => 26,
            // 44.3 for a float TIFF, the largest of the `image` crate's formats measured; the others were not.
            Format::Image(_) => 47,
        }
    }
}
