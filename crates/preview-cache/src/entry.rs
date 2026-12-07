//! The bytes of a cache entry.
//!
//! ```text
//! header: magic, description size, band counts, BLAKE3 of all that follows
//! image description (JSON), band sizes (u32), compressed bands
//! ```
//!
//! Samples are split into bands of rows, compressed on separate threads. Each is predicted from its left neighbour
//! in the same channel, then split into high and low bytes: neighbouring f16 values share their high bytes, which is
//! what Deflate can use, while the low bytes of a photo are mostly noise.

use decoded_image::{DecodedImage, SampleBuffer, f16};
use media_transport::ImageDescription;

use crate::CacheError;

const MAGIC: &[u8; 8] = b"IVPVW002";
/// Level 1 Zstd: multi-GB/s decompression and ~2x faster compression than Deflate fast.
const ZSTD_LEVEL: i32 = 1;
const HEADER_BYTES: usize = 56;
const DIGEST_AT: usize = 24;
/// Rows of a band.
const BAND_ROWS: usize = 128;
/// Interleaved channels of a working-space pixel.
const CHANNELS: usize = 4;

/// Compresses bands of `samples`, each `row` samples long with `channels` interleaved channels.
fn compress(samples: &[f16], row: usize, channels: usize) -> Result<Vec<Vec<u8>>, CacheError> {
    let chunks: Vec<&[f16]> = samples.chunks(row * BAND_ROWS).collect();
    let per_worker = chunks
        .len()
        .div_ceil(std::thread::available_parallelism().map_or(1, |count| count.get().min(16)))
        .max(1);
    let results: Vec<Result<Vec<Vec<u8>>, std::io::Error>> = std::thread::scope(|scope| {
        #[allow(
            clippy::needless_collect,
            reason = "every worker must be spawned before the first is joined"
        )]
        let handles: Vec<_> = chunks
            .chunks(per_worker)
            .map(|bands| {
                scope.spawn(move || {
                    bands
                        .iter()
                        .map(|band| compress_band(band, row, channels))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(std::io::Error::other("a compression thread panicked")))
            })
            .collect()
    });
    let mut bands = Vec::with_capacity(chunks.len());
    for result in results {
        bands.extend(result?);
    }
    Ok(bands)
}

fn compress_band(band: &[f16], row: usize, channels: usize) -> Result<Vec<u8>, std::io::Error> {
    let mut high = Vec::with_capacity(band.len());
    let mut low = Vec::with_capacity(band.len());
    for line in band.chunks(row) {
        for (index, sample) in line.iter().enumerate() {
            let left = index.checked_sub(channels).map_or(0, |at| line[at].to_bits());
            let [first, second] = sample.to_bits().wrapping_sub(left).to_be_bytes();
            high.push(first);
            low.push(second);
        }
    }
    let mut planes = Vec::with_capacity(band.len() * 2);
    planes.extend_from_slice(&high);
    planes.extend_from_slice(&low);
    zstd::bulk::compress(&planes, ZSTD_LEVEL)
}

/// Undoes [`compress`] for `count` samples.
fn decompress(bands: &[&[u8]], count: usize, row: usize, channels: usize) -> Result<Vec<f16>, CacheError> {
    let band_samples = row * BAND_ROWS;
    let mut out = vec![f16::ZERO; count];
    let chunks: Vec<&mut [f16]> = out.chunks_mut(band_samples).collect();
    if chunks.len() != bands.len() {
        return Err(CacheError::Entry("band count".to_owned()));
    }
    let work: Vec<(&[u8], &mut [f16])> = bands.iter().copied().zip(chunks).collect();
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(16));
    let per_worker = work.len().div_ceil(workers).max(1);
    let mut work = work;
    let results: Vec<Result<(), std::io::Error>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        while !work.is_empty() {
            let tail = work.split_off(work.len().saturating_sub(per_worker));
            handles.push(scope.spawn(move || {
                tail.into_iter()
                    .try_for_each(|(band, out)| decompress_band(band, out, row, channels))
            }));
        }
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(std::io::Error::other("a decompression thread panicked")))
            })
            .collect()
    });
    results.into_iter().collect::<Result<(), _>>()?;
    Ok(out)
}

fn decompress_band(band: &[u8], out: &mut [f16], row: usize, channels: usize) -> Result<(), std::io::Error> {
    let expected = out.len() * 2;
    let planes = zstd::bulk::decompress(band, expected)?;
    if planes.len() != expected {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "decompressed band size mismatch",
        ));
    }
    let (high, low) = planes.split_at(out.len());
    for (line, start) in out.chunks_mut(row).zip((0..).step_by(row)) {
        for index in 0..line.len() {
            let delta = u16::from_be_bytes([high[start + index], low[start + index]]);
            let left = index.checked_sub(channels).map_or(0, |at| line[at].to_bits());
            line[index] = f16::from_bits(delta.wrapping_add(left));
        }
    }
    Ok(())
}

fn u32_len(value: usize) -> Result<[u8; 4], CacheError> {
    u32::try_from(value)
        .map(u32::to_le_bytes)
        .map_err(|_| CacheError::Entry("a size exceeds 32 bits".to_owned()))
}

/// The bytes of an entry for `image`.
pub fn encode(image: &DecodedImage) -> Result<Vec<u8>, CacheError> {
    let description = ImageDescription::of(image);
    let row = image.width() as usize * CHANNELS;
    let pixels = compress(image.pixels(), row, CHANNELS)?;
    let map = match (image.gain_map(), description.gain_map_row()) {
        (Some(map), Some((width, channels))) => {
            let channels = usize::from(channels);
            compress(map.samples(), width as usize * channels, channels)?
        }
        _ => Vec::new(),
    };
    let json = serde_json::to_vec(&description).map_err(|e| CacheError::Entry(e.to_string()))?;
    let mut body = json.clone();
    for band in pixels.iter().chain(&map) {
        body.extend_from_slice(&u32_len(band.len())?);
    }
    for band in pixels.iter().chain(&map) {
        body.extend_from_slice(band);
    }
    let mut out = Vec::with_capacity(HEADER_BYTES + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&u32_len(json.len())?);
    out.extend_from_slice(&u32_len(pixels.len())?);
    out.extend_from_slice(&u32_len(map.len())?);
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(blake3::hash(&body).as_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let value = u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?);
    usize::try_from(value).ok()
}

/// The image in an entry, or `None` when the entry is damaged in any way.
pub fn decode(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.len() < HEADER_BYTES || !bytes.starts_with(MAGIC) {
        return None;
    }
    let (header, body) = bytes.split_at(HEADER_BYTES);
    if blake3::hash(body).as_bytes().as_slice() != &header[DIGEST_AT..DIGEST_AT + 32] {
        return None;
    }
    let (json_len, pixel_bands, map_bands) = (u32_at(header, 8)?, u32_at(header, 12)?, u32_at(header, 16)?);
    let description: ImageDescription = serde_json::from_slice(body.get(..json_len)?).ok()?;
    let band_count = pixel_bands.checked_add(map_bands)?;
    let sizes_at = json_len;
    let mut data_at = sizes_at.checked_add(band_count.checked_mul(4)?)?;
    let mut bands = Vec::with_capacity(band_count);
    for index in 0..band_count {
        let size = u32_at(body, sizes_at + index * 4)?;
        bands.push(body.get(data_at..data_at.checked_add(size)?)?);
        data_at += size;
    }
    let (pixel_data, map_data) = bands.split_at(pixel_bands);
    let row = description.width() as usize * CHANNELS;
    let pixels = decompress(pixel_data, description.pixel_samples()?, row, CHANNELS).ok()?;
    let gain_map = match description.gain_map_row() {
        Some((width, channels)) => {
            let channels = usize::from(channels);
            let row = width as usize * channels;
            let samples = decompress(map_data, description.gain_map_samples()?, row, channels).ok()?;
            Some(SampleBuffer::from(samples))
        }
        None => None,
    };
    description.into_image(pixels.into(), gain_map).ok()
}
