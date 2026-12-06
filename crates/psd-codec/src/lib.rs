//! Bounded decoding of the flattened composite stored in Photoshop PSD and PSB documents.
//!
//! Layers, masks, editable text and effects are intentionally skipped. Infinite Viewer only needs
//! the compatibility composite for Browse and Focus; files saved without that composite fail
//! closed instead of attempting to reproduce Photoshop's layer renderer.

#![forbid(unsafe_code)]

use std::io::Read;

use flate2::read::ZlibDecoder;
use image::{DynamicImage, ImageBuffer, Rgba};
use thiserror::Error;

/// Maximum Photoshop document read into the media worker.
pub const MAX_PSD_SOURCE_BYTES: usize = 256 * 1024 * 1024;
/// Maximum flattened composite size accepted before decoding.
pub const MAX_PSD_PIXELS: u64 = 50_000_000;

const MAX_CHANNELS: u16 = 8;
const MAX_PLANAR_BYTES: u64 = 384 * 1024 * 1024;
const PSD_SIGNATURE: &[u8; 4] = b"8BPS";

/// Metadata for a compatible flattened Photoshop document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PsdMetadata {
    pub width: u32,
    pub height: u32,
    pub version: PsdVersion,
    pub depth: u16,
}

/// Photoshop's standard and large-document container versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PsdVersion {
    Psd,
    Psb,
}

/// A bounded straight-alpha RGBA8 preview plus source metadata.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodedPsdPreview {
    pub metadata: PsdMetadata,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The flattened composite at its own precision, for the v2 working-space path: RGBA16, grey replicated, the
/// palette resolved and CMYK converted with the V1 formula at 16 bits.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodedPsdSamples {
    pub metadata: PsdMetadata,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u16>,
    /// The embedded ICC profile (image resource 1039), when the document has one.
    pub icc_profile: Option<Vec<u8>>,
    /// Whether the composite is greyscale, so an ICC profile is a grey one.
    pub grayscale: bool,
}

/// Redacted failure at the Photoshop composite boundary.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum PsdCodecError {
    #[error("Photoshop source exceeds the configured byte limit")]
    SourceTooLarge,
    #[error("Photoshop container header is invalid")]
    InvalidContainer,
    #[error("Photoshop document version is unsupported")]
    UnsupportedVersion,
    #[error("Photoshop dimensions are missing or invalid")]
    InvalidDimensions,
    #[error("Photoshop document exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("Photoshop channel layout is unsupported")]
    UnsupportedChannelLayout,
    #[error("Photoshop bit depth is unsupported")]
    UnsupportedDepth,
    #[error("Photoshop colour mode is unsupported")]
    UnsupportedColorMode,
    #[error("Photoshop composite compression is unsupported")]
    UnsupportedCompression,
    #[error("Photoshop predictive compression is unsupported for this bit depth")]
    UnsupportedPrediction,
    #[error("Photoshop composite exceeds the configured decoded-data limit")]
    DecodedDataLimitExceeded,
    #[error("Photoshop document is truncated")]
    Truncated,
    #[error("Photoshop section length is invalid")]
    InvalidSectionLength,
    #[error("Photoshop RLE composite is malformed")]
    InvalidRle,
    #[error("Photoshop ZIP composite is malformed")]
    InvalidZip,
    #[error("Photoshop preview edge must be greater than zero")]
    InvalidPreviewEdge,
    #[error("Photoshop decoded buffer is inconsistent with its dimensions")]
    InvalidDecodedBuffer,
}

/// Inspects the flattened compatibility composite without parsing Photoshop layers.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, truncated or unsupported input.
pub fn inspect_psd(bytes: &[u8], max_pixels: u64) -> Result<PsdMetadata, PsdCodecError> {
    Ok(parse_document(bytes, max_pixels)?.metadata())
}

/// Decodes the flattened compatibility composite and scales it to `max_edge`.
///
/// # Errors
///
/// Returns a bounded, redacted error for oversized, truncated, malformed or unsupported input.
pub fn decode_psd_preview(
    bytes: &[u8],
    max_edge: u16,
    max_pixels: u64,
) -> Result<DecodedPsdPreview, PsdCodecError> {
    if max_edge == 0 {
        return Err(PsdCodecError::InvalidPreviewEdge);
    }
    let document = parse_document(bytes, max_pixels)?;
    let rgba = decode_composite::<u8>(&document)?;
    let image = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(document.width, document.height, rgba)
        .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
    let target_width = document.width.min(u32::from(max_edge));
    let target_height = document.height.min(u32::from(max_edge));
    let preview = DynamicImage::ImageRgba8(image)
        .thumbnail(target_width, target_height)
        .to_rgba8();
    let (width, height) = preview.dimensions();
    Ok(DecodedPsdPreview {
        metadata: document.metadata(),
        width,
        height,
        rgba: preview.into_raw(),
    })
}

/// Decodes the flattened composite at full resolution and full precision (16-bit documents stay 16-bit), with the
/// embedded ICC profile. [`decode_psd_preview`] is unchanged.
///
/// # Errors
///
/// Returns the errors of [`decode_psd_preview`] other than the preview edge.
pub fn decode_psd_samples(bytes: &[u8], max_pixels: u64) -> Result<DecodedPsdSamples, PsdCodecError> {
    let document = parse_document(bytes, max_pixels)?;
    let rgba = decode_composite::<u16>(&document)?;
    Ok(DecodedPsdSamples {
        metadata: document.metadata(),
        width: document.width,
        height: document.height,
        rgba,
        icc_profile: document.icc_profile.map(<[u8]>::to_vec),
        grayscale: matches!(document.color_mode, ColorMode::Grayscale | ColorMode::Bitmap),
    })
}

/// A composite sample: `u8` for the V1 preview, `u16` for the v2 path. The `u8` instantiation is the V1 code.
trait Sample: Copy {
    const ZERO: Self;
    const MAX: Self;
    fn read(row: &[u8], x: u32, depth: u16) -> Result<Self, PsdCodecError>;
    fn from_palette(value: u8) -> Self;
    fn palette_index(self) -> usize;
    fn convert_cmyk(rgba: &mut [Self]);
}

impl Sample for u8 {
    const ZERO: Self = 0;
    const MAX: Self = Self::MAX;

    fn read(row: &[u8], x: u32, depth: u16) -> Result<Self, PsdCodecError> {
        sample_to_u8(row, x, depth)
    }

    fn from_palette(value: u8) -> Self {
        value
    }

    fn palette_index(self) -> usize {
        usize::from(self)
    }

    fn convert_cmyk(rgba: &mut [Self]) {
        convert_cmyk_to_rgb(rgba);
    }
}

impl Sample for u16 {
    const ZERO: Self = 0;
    const MAX: Self = Self::MAX;

    fn read(row: &[u8], x: u32, depth: u16) -> Result<Self, PsdCodecError> {
        sample_to_u16(row, x, depth)
    }

    fn from_palette(value: u8) -> Self {
        Self::from(value) * 257
    }

    fn palette_index(self) -> usize {
        usize::from(self / 257)
    }

    fn convert_cmyk(rgba: &mut [Self]) {
        convert_cmyk_to_rgb16(rgba);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    Bitmap,
    Grayscale,
    Indexed,
    Rgb,
    Cmyk,
}

impl ColorMode {
    const fn from_code(code: u16) -> Result<Self, PsdCodecError> {
        match code {
            0 => Ok(Self::Bitmap),
            1 => Ok(Self::Grayscale),
            2 => Ok(Self::Indexed),
            3 => Ok(Self::Rgb),
            4 => Ok(Self::Cmyk),
            _ => Err(PsdCodecError::UnsupportedColorMode),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compression {
    Raw,
    Rle,
    Zip,
    ZipPrediction,
}

impl Compression {
    const fn from_code(code: u16) -> Result<Self, PsdCodecError> {
        match code {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Rle),
            2 => Ok(Self::Zip),
            3 => Ok(Self::ZipPrediction),
            _ => Err(PsdCodecError::UnsupportedCompression),
        }
    }
}

#[derive(Debug)]
struct ParsedDocument<'a> {
    version: PsdVersion,
    channels: u16,
    width: u32,
    height: u32,
    depth: u16,
    color_mode: ColorMode,
    palette: Option<&'a [u8]>,
    icc_profile: Option<&'a [u8]>,
    compression: Compression,
    image_data: &'a [u8],
    row_bytes: usize,
    planar_bytes: usize,
}

impl ParsedDocument<'_> {
    const fn metadata(&self) -> PsdMetadata {
        PsdMetadata {
            width: self.width,
            height: self.height,
            version: self.version,
            depth: self.depth,
        }
    }
}

fn parse_document(bytes: &[u8], max_pixels: u64) -> Result<ParsedDocument<'_>, PsdCodecError> {
    if bytes.len() > MAX_PSD_SOURCE_BYTES {
        return Err(PsdCodecError::SourceTooLarge);
    }
    let mut reader = ByteReader::new(bytes);
    if reader.take(4)? != PSD_SIGNATURE {
        return Err(PsdCodecError::InvalidContainer);
    }
    let version = match reader.read_u16()? {
        1 => PsdVersion::Psd,
        2 => PsdVersion::Psb,
        _ => return Err(PsdCodecError::UnsupportedVersion),
    };
    if reader.take(6)?.iter().any(|byte| *byte != 0) {
        return Err(PsdCodecError::InvalidContainer);
    }
    let channels = reader.read_u16()?;
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(PsdCodecError::UnsupportedChannelLayout);
    }
    let height = reader.read_u32()?;
    let width = reader.read_u32()?;
    let pixels = checked_pixels(width, height, max_pixels.min(MAX_PSD_PIXELS))?;
    let depth = reader.read_u16()?;
    if !matches!(depth, 1 | 8 | 16) {
        return Err(PsdCodecError::UnsupportedDepth);
    }
    let color_mode = ColorMode::from_code(reader.read_u16()?)?;
    validate_layout(color_mode, channels, depth)?;

    let color_data_len =
        usize::try_from(reader.read_u32()?).map_err(|_| PsdCodecError::InvalidSectionLength)?;
    let color_data = reader.take(color_data_len)?;
    let palette = if color_mode == ColorMode::Indexed {
        if color_data.len() < 768 {
            return Err(PsdCodecError::InvalidSectionLength);
        }
        Some(&color_data[..768])
    } else {
        None
    };
    let resources_len =
        usize::try_from(reader.read_u32()?).map_err(|_| PsdCodecError::InvalidSectionLength)?;
    let icc_profile = find_icc_profile(reader.take(resources_len)?);
    match version {
        PsdVersion::Psd => skip_u32_section(&mut reader)?,
        PsdVersion::Psb => skip_u64_section(&mut reader)?,
    }

    let compression = Compression::from_code(reader.read_u16()?)?;
    if compression == Compression::ZipPrediction && depth != 8 {
        return Err(PsdCodecError::UnsupportedPrediction);
    }
    let row_bits = u64::from(width)
        .checked_mul(u64::from(depth))
        .ok_or(PsdCodecError::DecodedDataLimitExceeded)?;
    let row_bytes =
        usize::try_from(row_bits.div_ceil(8)).map_err(|_| PsdCodecError::DecodedDataLimitExceeded)?;
    let planar_bytes_u64 = u64::try_from(row_bytes)
        .ok()
        .and_then(|row| row.checked_mul(u64::from(height)))
        .and_then(|plane| plane.checked_mul(u64::from(channels)))
        .ok_or(PsdCodecError::DecodedDataLimitExceeded)?;
    if planar_bytes_u64 > MAX_PLANAR_BYTES {
        return Err(PsdCodecError::DecodedDataLimitExceeded);
    }
    let rgba_bytes = pixels
        .checked_mul(4)
        .ok_or(PsdCodecError::DecodedDataLimitExceeded)?;
    if usize::try_from(rgba_bytes).is_err() {
        return Err(PsdCodecError::DecodedDataLimitExceeded);
    }
    Ok(ParsedDocument {
        version,
        channels,
        width,
        height,
        depth,
        color_mode,
        palette,
        icc_profile,
        compression,
        image_data: reader.remaining(),
        row_bytes,
        planar_bytes: usize::try_from(planar_bytes_u64)
            .map_err(|_| PsdCodecError::DecodedDataLimitExceeded)?,
    })
}

const fn validate_layout(color_mode: ColorMode, channels: u16, depth: u16) -> Result<(), PsdCodecError> {
    let supported = match color_mode {
        ColorMode::Bitmap => depth == 1 && channels == 1,
        ColorMode::Grayscale => matches!(depth, 8 | 16) && matches!(channels, 1 | 2),
        ColorMode::Indexed => depth == 8 && channels == 1,
        ColorMode::Rgb => matches!(depth, 8 | 16) && matches!(channels, 3 | 4),
        ColorMode::Cmyk => matches!(depth, 8 | 16) && channels == 4,
    };
    if supported {
        Ok(())
    } else {
        Err(PsdCodecError::UnsupportedChannelLayout)
    }
}

fn checked_pixels(width: u32, height: u32, max_pixels: u64) -> Result<u64, PsdCodecError> {
    if width == 0 || height == 0 {
        return Err(PsdCodecError::InvalidDimensions);
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(PsdCodecError::PixelLimitExceeded)?;
    if pixels > max_pixels {
        return Err(PsdCodecError::PixelLimitExceeded);
    }
    Ok(pixels)
}

fn skip_u32_section(reader: &mut ByteReader<'_>) -> Result<(), PsdCodecError> {
    let len = usize::try_from(reader.read_u32()?).map_err(|_| PsdCodecError::InvalidSectionLength)?;
    reader.take(len)?;
    Ok(())
}

/// Image resource 1039, the ICC profile. A malformed resource section yields no profile rather than an error, as
/// the V1 preview never parsed this section.
fn find_icc_profile(resources: &[u8]) -> Option<&[u8]> {
    const ICC_PROFILE_RESOURCE: u16 = 0x040f;
    let mut reader = ByteReader::new(resources);
    while let Ok(signature) = reader.take(4) {
        if signature != b"8BIM" {
            return None;
        }
        let id = reader.read_u16().ok()?;
        let name_len = usize::from(*reader.take(1).ok()?.first()?);
        // The Pascal name and its length byte together are padded to an even size.
        reader.take(name_len + (name_len + 1) % 2).ok()?;
        let data_len = usize::try_from(reader.read_u32().ok()?).ok()?;
        let data = reader.take(data_len).ok()?;
        if data_len % 2 == 1 {
            reader.take(1).ok()?;
        }
        if id == ICC_PROFILE_RESOURCE && !data.is_empty() {
            return Some(data);
        }
    }
    None
}

fn skip_u64_section(reader: &mut ByteReader<'_>) -> Result<(), PsdCodecError> {
    let len = usize::try_from(reader.read_u64()?).map_err(|_| PsdCodecError::InvalidSectionLength)?;
    reader.take(len)?;
    Ok(())
}

fn decode_composite<T: Sample>(document: &ParsedDocument<'_>) -> Result<Vec<T>, PsdCodecError> {
    let rgba_len = u64::from(document.width)
        .checked_mul(u64::from(document.height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
    let mut rgba = vec![T::ZERO; rgba_len];
    for alpha in rgba[3..].iter_mut().step_by(4) {
        *alpha = T::MAX;
    }
    match document.compression {
        Compression::Raw => decode_raw(document, &mut rgba)?,
        Compression::Rle => decode_rle(document, &mut rgba)?,
        Compression::Zip | Compression::ZipPrediction => decode_zip(document, &mut rgba)?,
    }
    if document.color_mode == ColorMode::Cmyk {
        T::convert_cmyk(&mut rgba);
    }
    Ok(rgba)
}

fn decode_raw<T: Sample>(document: &ParsedDocument<'_>, rgba: &mut [T]) -> Result<(), PsdCodecError> {
    if document.image_data.len() < document.planar_bytes {
        return Err(PsdCodecError::Truncated);
    }
    write_planar(document, &document.image_data[..document.planar_bytes], rgba)
}

fn decode_rle<T: Sample>(document: &ParsedDocument<'_>, rgba: &mut [T]) -> Result<(), PsdCodecError> {
    let count_bytes = match document.version {
        PsdVersion::Psd => 2_usize,
        PsdVersion::Psb => 4_usize,
    };
    let row_count = usize::from(document.channels)
        .checked_mul(usize::try_from(document.height).map_err(|_| PsdCodecError::InvalidRle)?)
        .ok_or(PsdCodecError::InvalidRle)?;
    let table_len = row_count
        .checked_mul(count_bytes)
        .ok_or(PsdCodecError::InvalidRle)?;
    if document.image_data.len() < table_len {
        return Err(PsdCodecError::Truncated);
    }
    let mut counts = ByteReader::new(&document.image_data[..table_len]);
    let mut compressed = ByteReader::new(&document.image_data[table_len..]);
    let mut row = vec![0_u8; document.row_bytes];
    for channel in 0..document.channels {
        for row_index in 0..document.height {
            let encoded_len = match document.version {
                PsdVersion::Psd => usize::from(counts.read_u16()?),
                PsdVersion::Psb => {
                    usize::try_from(counts.read_u32()?).map_err(|_| PsdCodecError::InvalidRle)?
                }
            };
            decode_packbits(compressed.take(encoded_len)?, &mut row)?;
            write_row(document, channel, row_index, &row, rgba)?;
        }
    }
    Ok(())
}

fn decode_zip<T: Sample>(document: &ParsedDocument<'_>, rgba: &mut [T]) -> Result<(), PsdCodecError> {
    let limit = u64::try_from(document.planar_bytes)
        .map_err(|_| PsdCodecError::DecodedDataLimitExceeded)?
        .saturating_add(1);
    let mut decoder = ZlibDecoder::new(document.image_data);
    let mut planar = Vec::with_capacity(document.planar_bytes);
    decoder
        .by_ref()
        .take(limit)
        .read_to_end(&mut planar)
        .map_err(|_| PsdCodecError::InvalidZip)?;
    if planar.len() != document.planar_bytes {
        return Err(PsdCodecError::InvalidZip);
    }
    if document.compression == Compression::ZipPrediction {
        reverse_prediction(document, &mut planar)?;
    }
    write_planar(document, &planar, rgba)
}

fn reverse_prediction(document: &ParsedDocument<'_>, planar: &mut [u8]) -> Result<(), PsdCodecError> {
    if document.depth != 8 {
        return Err(PsdCodecError::UnsupportedPrediction);
    }
    for row in planar.chunks_exact_mut(document.row_bytes) {
        for index in 1..row.len() {
            row[index] = row[index].wrapping_add(row[index - 1]);
        }
    }
    Ok(())
}

fn write_planar<T: Sample>(
    document: &ParsedDocument<'_>,
    planar: &[u8],
    rgba: &mut [T],
) -> Result<(), PsdCodecError> {
    let height = usize::try_from(document.height).map_err(|_| PsdCodecError::InvalidDecodedBuffer)?;
    let plane_bytes = document
        .row_bytes
        .checked_mul(height)
        .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
    let expected = plane_bytes
        .checked_mul(usize::from(document.channels))
        .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
    if planar.len() != expected {
        return Err(PsdCodecError::InvalidDecodedBuffer);
    }
    for channel in 0..document.channels {
        let channel_offset = usize::from(channel)
            .checked_mul(plane_bytes)
            .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
        for row_index in 0..document.height {
            let row_offset = channel_offset
                .checked_add(
                    usize::try_from(row_index)
                        .map_err(|_| PsdCodecError::InvalidDecodedBuffer)?
                        .saturating_mul(document.row_bytes),
                )
                .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            let row_end = row_offset
                .checked_add(document.row_bytes)
                .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            let row = planar
                .get(row_offset..row_end)
                .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            write_row(document, channel, row_index, row, rgba)?;
        }
    }
    Ok(())
}

fn write_row<T: Sample>(
    document: &ParsedDocument<'_>,
    channel: u16,
    row_index: u32,
    row: &[u8],
    rgba: &mut [T],
) -> Result<(), PsdCodecError> {
    let row_start = u64::from(row_index)
        .checked_mul(u64::from(document.width))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
    for x in 0..document.width {
        let value = T::read(row, x, document.depth)?;
        let pixel = row_start
            .checked_add(
                usize::try_from(x)
                    .map_err(|_| PsdCodecError::InvalidDecodedBuffer)?
                    .saturating_mul(4),
            )
            .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
        let pixel_end = pixel.checked_add(4).ok_or(PsdCodecError::InvalidDecodedBuffer)?;
        let target = rgba
            .get_mut(pixel..pixel_end)
            .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
        match document.color_mode {
            ColorMode::Bitmap | ColorMode::Grayscale => match channel {
                0 => target[..3].fill(value),
                1 => target[3] = value,
                _ => return Err(PsdCodecError::UnsupportedChannelLayout),
            },
            ColorMode::Indexed => {
                let palette = document.palette.ok_or(PsdCodecError::InvalidSectionLength)?;
                let index = value.palette_index();
                target[0] = T::from_palette(palette[index]);
                target[1] = T::from_palette(palette[256 + index]);
                target[2] = T::from_palette(palette[512 + index]);
            }
            ColorMode::Rgb | ColorMode::Cmyk => {
                let slot = target
                    .get_mut(usize::from(channel))
                    .ok_or(PsdCodecError::UnsupportedChannelLayout)?;
                *slot = value;
            }
        }
    }
    Ok(())
}

fn sample_to_u8(row: &[u8], x: u32, depth: u16) -> Result<u8, PsdCodecError> {
    let x = usize::try_from(x).map_err(|_| PsdCodecError::InvalidDecodedBuffer)?;
    match depth {
        1 => {
            let byte = *row.get(x / 8).ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            let bit = (byte >> (7 - x % 8)) & 1;
            Ok(if bit == 0 { u8::MAX } else { 0 })
        }
        8 => row.get(x).copied().ok_or(PsdCodecError::InvalidDecodedBuffer),
        16 => {
            let offset = x.checked_mul(2).ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            let end = offset.checked_add(2).ok_or(PsdCodecError::InvalidDecodedBuffer)?;
            let bytes: [u8; 2] = row
                .get(offset..end)
                .ok_or(PsdCodecError::InvalidDecodedBuffer)?
                .try_into()
                .map_err(|_| PsdCodecError::InvalidDecodedBuffer)?;
            let sample = u32::from(u16::from_be_bytes(bytes));
            u8::try_from((sample + 128) / 257).map_err(|_| PsdCodecError::InvalidDecodedBuffer)
        }
        _ => Err(PsdCodecError::UnsupportedDepth),
    }
}

/// [`sample_to_u8`] without the rounding to 8 bits.
fn sample_to_u16(row: &[u8], x: u32, depth: u16) -> Result<u16, PsdCodecError> {
    if depth == 16 {
        let offset = usize::try_from(x)
            .ok()
            .and_then(|x| x.checked_mul(2))
            .ok_or(PsdCodecError::InvalidDecodedBuffer)?;
        let bytes: [u8; 2] = row
            .get(offset..offset + 2)
            .ok_or(PsdCodecError::InvalidDecodedBuffer)?
            .try_into()
            .map_err(|_| PsdCodecError::InvalidDecodedBuffer)?;
        Ok(u16::from_be_bytes(bytes))
    } else {
        sample_to_u8(row, x, depth).map(|value| u16::from(value) * 257)
    }
}

/// [`convert_cmyk_to_rgb`] at 16 bits: Photoshop stores inverted ink, 65535 meaning none.
fn convert_cmyk_to_rgb16(rgba: &mut [u16]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let black = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            let value = (u32::from(*channel) + black).saturating_sub(u32::from(u16::MAX));
            *channel = u16::try_from(value.min(u32::from(u16::MAX))).unwrap_or(0);
        }
        pixel[3] = u16::MAX;
    }
}

fn convert_cmyk_to_rgb(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let cyan = u16::from(pixel[0]);
        let magenta = u16::from(pixel[1]);
        let yellow = u16::from(pixel[2]);
        let black = u16::from(pixel[3]);
        pixel[0] = u8::try_from(cyan.saturating_add(black).saturating_sub(255).min(255)).unwrap_or(0);
        pixel[1] = u8::try_from(magenta.saturating_add(black).saturating_sub(255).min(255)).unwrap_or(0);
        pixel[2] = u8::try_from(yellow.saturating_add(black).saturating_sub(255).min(255)).unwrap_or(0);
        pixel[3] = u8::MAX;
    }
}

fn decode_packbits(input: &[u8], output: &mut [u8]) -> Result<(), PsdCodecError> {
    output.fill(0);
    let mut source = 0_usize;
    let mut target = 0_usize;
    while source < input.len() && target < output.len() {
        let control = input[source].cast_signed();
        source += 1;
        match control {
            0..=127 => {
                let count = usize::try_from(i16::from(control) + 1).map_err(|_| PsdCodecError::InvalidRle)?;
                let source_end = source.checked_add(count).ok_or(PsdCodecError::InvalidRle)?;
                let target_end = target.checked_add(count).ok_or(PsdCodecError::InvalidRle)?;
                let literal = input.get(source..source_end).ok_or(PsdCodecError::InvalidRle)?;
                let destination = output
                    .get_mut(target..target_end)
                    .ok_or(PsdCodecError::InvalidRle)?;
                destination.copy_from_slice(literal);
                source = source_end;
                target = target_end;
            }
            -127..=-1 => {
                let count =
                    usize::try_from(1_i16 - i16::from(control)).map_err(|_| PsdCodecError::InvalidRle)?;
                let value = *input.get(source).ok_or(PsdCodecError::InvalidRle)?;
                source += 1;
                let target_end = target.checked_add(count).ok_or(PsdCodecError::InvalidRle)?;
                let destination = output
                    .get_mut(target..target_end)
                    .ok_or(PsdCodecError::InvalidRle)?;
                destination.fill(value);
                target = target_end;
            }
            -128 => {}
        }
    }
    if target != output.len() || input[source..].iter().any(|byte| *byte != 128) {
        return Err(PsdCodecError::InvalidRle);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], PsdCodecError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(PsdCodecError::InvalidSectionLength)?;
        let value = self.bytes.get(self.offset..end).ok_or(PsdCodecError::Truncated)?;
        self.offset = end;
        Ok(value)
    }

    fn read_u16(&mut self) -> Result<u16, PsdCodecError> {
        let bytes: [u8; 2] = self.take(2)?.try_into().map_err(|_| PsdCodecError::Truncated)?;
        Ok(u16::from_be_bytes(bytes))
    }

    fn read_u32(&mut self) -> Result<u32, PsdCodecError> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| PsdCodecError::Truncated)?;
        Ok(u32::from_be_bytes(bytes))
    }

    fn read_u64(&mut self) -> Result<u64, PsdCodecError> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| PsdCodecError::Truncated)?;
        Ok(u64::from_be_bytes(bytes))
    }

    fn remaining(self) -> &'a [u8] {
        self.bytes.get(self.offset..).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use base64::Engine as _;
    use flate2::{Compression, write::ZlibEncoder};

    use super::{
        DecodedPsdPreview, PsdCodecError, PsdVersion, decode_packbits, decode_psd_preview,
        decode_psd_samples, inspect_psd,
    };

    const UPSTREAM_LAYERED_RGB: &str =
        include_str!("../../../tests/fixtures/upstream-psd-0.3.5-layered-rgb.psd.b64");
    const UPSTREAM_RLE_ALPHA: &str =
        include_str!("../../../tests/fixtures/upstream-psd-0.3.5-rle-alpha.psd.b64");
    const UPSTREAM_GRAYSCALE_16: &str =
        include_str!("../../../tests/fixtures/upstream-psd-0.3.5-grayscale-16.psd.b64");
    const UPSTREAM_GIMP_EMPTY_CHANNEL: &str =
        include_str!("../../../tests/fixtures/upstream-psd-0.3.5-gimp-empty-channel.psd.b64");

    fn decode_fixture(encoded: &str) -> Result<Vec<u8>, base64::DecodeError> {
        base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the fixture builder mirrors the independent PSD header and composite fields"
    )]
    fn document(
        version: PsdVersion,
        channels: u16,
        width: u32,
        height: u32,
        depth: u16,
        color_mode: u16,
        color_data: &[u8],
        compression: u16,
        image_data: &[u8],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"8BPS");
        bytes.extend_from_slice(&(if version == PsdVersion::Psd { 1_u16 } else { 2 }).to_be_bytes());
        bytes.extend_from_slice(&[0; 6]);
        bytes.extend_from_slice(&channels.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&depth.to_be_bytes());
        bytes.extend_from_slice(&color_mode.to_be_bytes());
        bytes.extend_from_slice(&u32::try_from(color_data.len()).unwrap_or(u32::MAX).to_be_bytes());
        bytes.extend_from_slice(color_data);
        bytes.extend_from_slice(&0_u32.to_be_bytes());
        match version {
            PsdVersion::Psd => bytes.extend_from_slice(&0_u32.to_be_bytes()),
            PsdVersion::Psb => bytes.extend_from_slice(&0_u64.to_be_bytes()),
        }
        bytes.extend_from_slice(&compression.to_be_bytes());
        bytes.extend_from_slice(image_data);
        bytes
    }

    fn raw_rgb_2x1(version: PsdVersion) -> Vec<u8> {
        document(version, 4, 2, 1, 8, 3, &[], 0, &[255, 0, 0, 255, 0, 0, 255, 128])
    }

    fn assert_raw_preview(decoded: &DecodedPsdPreview, version: PsdVersion) {
        assert_eq!(decoded.metadata.version, version);
        assert_eq!((decoded.metadata.width, decoded.metadata.height), (2, 1));
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba, [255, 0, 0, 255, 0, 255, 0, 128]);
    }

    #[test]
    fn decodes_raw_psd_and_psb_composites() -> Result<(), PsdCodecError> {
        for version in [PsdVersion::Psd, PsdVersion::Psb] {
            let bytes = raw_rgb_2x1(version);
            assert_eq!(inspect_psd(&bytes, 2)?.version, version);
            assert_raw_preview(&decode_psd_preview(&bytes, 16, 2)?, version);
        }
        Ok(())
    }

    #[test]
    fn decodes_rle_and_zip_prediction() -> Result<(), Box<dyn std::error::Error>> {
        let rle_rows = [2_u16, 2, 2]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .chain([255_u8, 240, 255, 120, 255, 30])
            .collect::<Vec<_>>();
        let rle = document(PsdVersion::Psd, 3, 2, 1, 8, 3, &[], 1, &rle_rows);
        let decoded = decode_psd_preview(&rle, 16, 2)?;
        assert_eq!(decoded.rgba, [240, 120, 30, 255, 240, 120, 30, 255]);

        let predicted = [10_u8, 10, 40, 10, 70, 10];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&predicted)?;
        let zip = document(PsdVersion::Psd, 3, 2, 1, 8, 3, &[], 3, &encoder.finish()?);
        let decoded = decode_psd_preview(&zip, 16, 2)?;
        assert_eq!(decoded.rgba, [10, 40, 70, 255, 20, 50, 80, 255]);
        Ok(())
    }

    #[test]
    fn decodes_indexed_bitmap_and_sixteen_bit_cmyk() -> Result<(), PsdCodecError> {
        let mut palette = vec![0_u8; 768];
        palette[7] = 12;
        palette[256 + 7] = 34;
        palette[512 + 7] = 56;
        let indexed = document(PsdVersion::Psd, 1, 1, 1, 8, 2, &palette, 0, &[7]);
        assert_eq!(decode_psd_preview(&indexed, 1, 1)?.rgba, [12, 34, 56, 255]);

        let bitmap = document(PsdVersion::Psd, 1, 2, 1, 1, 0, &[], 0, &[0b0100_0000]);
        assert_eq!(
            decode_psd_preview(&bitmap, 2, 2)?.rgba,
            [255, 255, 255, 255, 0, 0, 0, 255]
        );

        let cmyk = document(
            PsdVersion::Psd,
            4,
            1,
            1,
            16,
            4,
            &[],
            0,
            &[0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff],
        );
        assert_eq!(decode_psd_preview(&cmyk, 1, 1)?.rgba, [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn malformed_and_oversized_inputs_fail_closed() {
        let mut valid = raw_rgb_2x1(PsdVersion::Psd);
        assert!(matches!(
            inspect_psd(&valid, 1),
            Err(PsdCodecError::PixelLimitExceeded)
        ));
        assert!(matches!(
            inspect_psd(&valid[..20], 2),
            Err(PsdCodecError::Truncated)
        ));
        valid[0] = b'X';
        assert!(matches!(
            inspect_psd(&valid, 2),
            Err(PsdCodecError::InvalidContainer)
        ));

        let mut output = [0_u8; 2];
        assert!(matches!(
            decode_packbits(&[3, 1], &mut output),
            Err(PsdCodecError::InvalidRle)
        ));
    }

    #[test]
    fn decodes_external_photoshop_and_gimp_compatibility_composites() -> Result<(), Box<dyn std::error::Error>>
    {
        let layered = decode_psd_preview(&decode_fixture(UPSTREAM_LAYERED_RGB)?, 640, 1)?;
        assert_eq!((layered.width, layered.height), (1, 1));
        assert_eq!(layered.rgba, [255, 0, 0, 255]);

        let rle_alpha = decode_psd_preview(&decode_fixture(UPSTREAM_RLE_ALPHA)?, 640, 256)?;
        assert_eq!((rle_alpha.width, rle_alpha.height), (16, 16));
        for (index, pixel) in rle_alpha.rgba.chunks_exact(4).enumerate() {
            let x = index % 16;
            let y = index / 16;
            if (1..=9).contains(&x) && (1..=9).contains(&y) {
                assert_eq!(pixel, [255, 0, 0, 255]);
            } else {
                assert_eq!(pixel[3], 0);
            }
        }

        let grayscale = decode_psd_preview(&decode_fixture(UPSTREAM_GRAYSCALE_16)?, 640, 1)?;
        assert_eq!(grayscale.metadata.depth, 16);
        assert_eq!(grayscale.rgba, [175, 175, 175, 255]);

        let gimp = decode_psd_preview(&decode_fixture(UPSTREAM_GIMP_EMPTY_CHANNEL)?, 640, 1)?;
        assert_eq!((gimp.width, gimp.height), (1, 1));
        assert_eq!(gimp.rgba, [255, 255, 255, 0]);
        Ok(())
    }

    /// One image resource block: signature, id, padded Pascal name, length and padded data.
    fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut block = b"8BIM".to_vec();
        block.extend_from_slice(&id.to_be_bytes());
        block.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
        block.extend_from_slice(name);
        if (name.len() + 1) % 2 == 1 {
            block.push(0);
        }
        block.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
        block.extend_from_slice(data);
        if data.len() % 2 == 1 {
            block.push(0);
        }
        block
    }

    /// `document` with `resources` in place of its empty image resource section.
    fn with_resources(mut bytes: Vec<u8>, color_data_len: usize, resources: &[u8]) -> Vec<u8> {
        let offset = 26 + 4 + color_data_len;
        let mut section = u32::try_from(resources.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes()
            .to_vec();
        section.extend_from_slice(resources);
        bytes.splice(offset..offset + 4, section);
        bytes
    }

    #[test]
    fn full_precision_samples_keep_sixteen_bits_and_the_icc_profile() -> Result<(), Box<dyn std::error::Error>>
    {
        let planar: Vec<u8> = [1_000_u16, 1_001, 40_000, 40_003, u16::MAX, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let profile = b"odd-length ICC payload";
        let resources = [resource(0x03ed, b"ab", b"xyz"), resource(0x040f, b"", profile)].concat();
        let bytes = with_resources(
            document(PsdVersion::Psd, 3, 2, 1, 16, 3, &[], 0, &planar),
            0,
            &resources,
        );
        let samples = decode_psd_samples(&bytes, 2)?;
        assert_eq!(
            samples.rgba,
            [1_000, 40_000, u16::MAX, u16::MAX, 1_001, 40_003, 0, u16::MAX]
        );
        assert_eq!(samples.icc_profile.as_deref(), Some(&profile[..]));
        assert!(!samples.grayscale);
        // The V1 preview still rounds each sample to 8 bits, where 1000 and 1001 are one level.
        let preview = decode_psd_preview(&bytes, 16, 2)?;
        let rounded: Vec<u8> = samples
            .rgba
            .iter()
            .map(|&v| u8::try_from((u32::from(v) + 128) / 257).unwrap_or(u8::MAX))
            .collect();
        assert_eq!(preview.rgba, rounded);
        assert_eq!(preview.rgba[0], preview.rgba[4]);

        // A truncated resource yields no profile and changes nothing else.
        let broken = with_resources(
            document(PsdVersion::Psd, 3, 2, 1, 16, 3, &[], 0, &planar),
            0,
            &resource(0x040f, b"", profile)[..10],
        );
        assert_eq!(decode_psd_samples(&broken, 2)?.icc_profile, None);
        assert_eq!(decode_psd_preview(&broken, 16, 2)?.rgba, preview.rgba);

        let gray = decode_psd_samples(&decode_fixture(UPSTREAM_GRAYSCALE_16)?, 1)?;
        assert!(gray.grayscale);
        let gray_preview = decode_psd_preview(&decode_fixture(UPSTREAM_GRAYSCALE_16)?, 16, 1)?;
        assert_eq!(
            u8::try_from((u32::from(gray.rgba[0]) + 128) / 257)?,
            gray_preview.rgba[0]
        );
        Ok(())
    }

    #[test]
    fn eight_bit_and_cmyk_documents_widen_without_changing_values() -> Result<(), Box<dyn std::error::Error>>
    {
        let bytes = raw_rgb_2x1(PsdVersion::Psd);
        let samples = decode_psd_samples(&bytes, 2)?;
        let preview = decode_psd_preview(&bytes, 16, 2)?;
        assert_eq!(
            samples.rgba,
            preview
                .rgba
                .iter()
                .map(|&v| u16::from(v) * 257)
                .collect::<Vec<_>>()
        );
        // Inverted CMYK: 65535 is no ink. No ink at all is white; full black ink is black.
        let cmyk: Vec<u8> = [u16::MAX, 0, u16::MAX, 0, u16::MAX, 0, u16::MAX, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let cmyk = decode_psd_samples(&document(PsdVersion::Psd, 4, 2, 1, 16, 4, &[], 0, &cmyk), 2)?;
        assert_eq!(
            cmyk.rgba,
            [u16::MAX, u16::MAX, u16::MAX, u16::MAX, 0, 0, 0, u16::MAX]
        );
        Ok(())
    }
}
