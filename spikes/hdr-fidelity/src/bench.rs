//! Cost measurements: decode-to-f16 time/memory, 512 px tile pyramid, BC6H/BC7 thumbnails,
//! f16 + zstd cache sizes. Synthetic "photo-like" content (no personal images).

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use half::f16;
use image::{ImageBuffer, ImageEncoder, Rgba};

use crate::color::{self, Eetf, Primaries};
use crate::contract::DecodedImage;
use crate::decode;
use crate::gpu::{Gpu, Target};
use crate::transform::OutputTransform;

/// Heap accounting hooks, fed by the counting allocator installed in the binary.
pub static CURRENT: AtomicUsize = AtomicUsize::new(0);
pub static PEAK: AtomicUsize = AtomicUsize::new(0);

fn reset_peak() -> usize {
    let now = CURRENT.load(Ordering::Relaxed);
    PEAK.store(now, Ordering::Relaxed);
    now
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scenario {
    pub name: String,
    pub sample_count: usize,
    pub warmup_count: usize,
    pub measured_duration_ms: f64,
    pub p50_us: f64,
    pub p95_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
    pub min_us: f64,
    /// Peak heap growth above the pre-sample baseline (max over samples), bytes.
    pub peak_heap_bytes: usize,
    pub details: serde_json::Value,
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    // Nearest-rank.
    let rank = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// Runs `f` `warmup + samples` times; returns the scenario and the last result.
pub fn measure<T>(name: &str, warmup: usize, samples: usize, mut f: impl FnMut() -> T) -> (Scenario, T) {
    let mut last = None;
    for _ in 0..warmup {
        drop(last.take());
        last = Some(f());
    }
    let mut times = Vec::with_capacity(samples);
    let mut peak = 0usize;
    let started = Instant::now();
    for _ in 0..samples {
        drop(last.take());
        let base = reset_peak();
        let t = Instant::now();
        let result = f();
        times.push(t.elapsed().as_secs_f64() * 1e6);
        peak = peak.max(PEAK.load(Ordering::Relaxed).saturating_sub(base));
        last = Some(result);
    }
    let duration = started.elapsed().as_secs_f64() * 1e3;
    times.sort_by(f64::total_cmp);
    let scenario = Scenario {
        name: name.to_owned(),
        sample_count: samples,
        warmup_count: warmup,
        measured_duration_ms: duration,
        p50_us: quantile(&times, 0.50),
        p95_us: quantile(&times, 0.95),
        p99_us: quantile(&times, 0.99),
        max_us: *times.last().unwrap_or(&0.0),
        min_us: *times.first().unwrap_or(&0.0),
        peak_heap_bytes: peak,
        details: serde_json::Value::Null,
    };
    eprintln!(
        "{:<58} n={:<3} p50 {:>10.1} ms  p95 {:>10.1} ms  max {:>10.1} ms  peak heap {:>7.1} MiB",
        scenario.name,
        samples,
        scenario.p50_us / 1e3,
        scenario.p95_us / 1e3,
        scenario.max_us / 1e3,
        peak as f64 / 1048576.0
    );
    (scenario, last.unwrap_or_else(|| f()))
}

// ---------------------------------------------------------------------------------------------
// Synthetic photo-like content

fn hash(x: u32, y: u32, s: u32) -> f32 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (tx, ty) = (x - xi, y - yi);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (xi, yi) = (xi as u32, yi as u32);
    let a = hash(xi, yi, s) + (hash(xi + 1, yi, s) - hash(xi, yi, s)) * sx;
    let b = hash(xi, yi + 1, s) + (hash(xi + 1, yi + 1, s) - hash(xi, yi + 1, s)) * sx;
    a + (b - a) * sy
}

/// Linear Rec.2020 relative scene: fBm structure, colour variation, a few HDR highlights (up to
/// ~8x reference white) and ~0.6 % per-pixel noise so lossless compressors see sensor-like entropy.
#[must_use]
pub fn photo_like(width: u32, height: u32) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; (width * height) as usize];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let rows = (height as usize).div_ceil(threads);
    std::thread::scope(|scope| {
        for (band, chunk) in out.chunks_mut(rows * width as usize).enumerate() {
            scope.spawn(move || {
                for (i, px) in chunk.iter_mut().enumerate() {
                    let x = (i % width as usize) as u32;
                    let y = (band * rows + i / width as usize) as u32;
                    let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
                    let mut lum = 0.0;
                    let mut amp = 0.5;
                    let mut freq = 4.0;
                    for octave in 0..6 {
                        lum += amp * value_noise(u * freq, v * freq * 0.66, octave);
                        amp *= 0.5;
                        freq *= 2.1;
                    }
                    let base = 0.02 + 0.6 * lum * lum;
                    let hue = value_noise(u * 3.0, v * 2.0, 99);
                    let highlight = (value_noise(u * 9.0, v * 6.0, 7) - 0.82).max(0.0) * 45.0;
                    let n = (hash(x, y, 1234) - 0.5) * 0.012;
                    let l = (base + highlight) * (1.0 + n);
                    *px = [l * (0.8 + 0.4 * hue), l, l * (1.2 - 0.4 * hue)];
                }
            });
        }
    });
    out
}

fn encode_pq_png(width: u32, height: u32, scene: &[[f32; 3]]) -> Vec<u8> {
    let raw: Vec<u16> = scene
        .iter()
        .flat_map(|p| {
            let s = p.map(|c| (color::pq_inverse_eotf(f64::from(c) * color::REFERENCE_WHITE_NITS) * 65535.0).round() as u16);
            [s[0], s[1], s[2], 65535]
        })
        .collect();
    let image: ImageBuffer<Rgba<u16>, Vec<u16>> = ImageBuffer::from_raw(width, height, raw).unwrap_or_default();
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        Cursor::new(&mut png),
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    let bytes: Vec<u8> = image.as_raw().iter().flat_map(|v| v.to_ne_bytes()).collect();
    let _ = encoder.write_image(&bytes, width, height, image::ExtendedColorType::Rgba16);
    let mut chunk = vec![0, 0, 0, 4];
    chunk.extend_from_slice(b"cICP");
    chunk.extend_from_slice(&[9, 16, 0, 1]);
    let crc = crc32(&chunk[4..]);
    chunk.extend_from_slice(&crc.to_be_bytes());
    png.splice(33..33, chunk);
    png
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for b in bytes {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn encode_p3_tiff(width: u32, height: u32, scene: &[[f32; 3]]) -> Vec<u8> {
    let to_p3 = color::conversion(Primaries::Rec2020, Primaries::DisplayP3);
    let raw: Vec<u8> = scene
        .iter()
        .flat_map(|p| {
            let p3 = color::mul_vec(&to_p3, p.map(f64::from));
            let s = p3.map(|c| (color::srgb_oetf(c.clamp(0.0, 1.0)) * 65535.0).round() as u16);
            [s[0], s[1], s[2], 65535]
        })
        .flat_map(u16::to_ne_bytes)
        .collect();
    let mut out = Vec::new();
    let mut encoder = image::codecs::tiff::TiffEncoder::new(Cursor::new(&mut out));
    let _ = encoder.set_icc_profile(crate::fixtures::display_p3_icc());
    let _ = encoder.write_image(&raw, width, height, image::ExtendedColorType::Rgba16);
    out
}

fn sdr_rgb8(scene: &[[f32; 3]]) -> Vec<u8> {
    let to709 = color::conversion(Primaries::Rec2020, Primaries::Srgb);
    scene
        .iter()
        .flat_map(|p| {
            let s = color::soft_clip(Primaries::Srgb, color::mul_vec(&to709, p.map(f64::from)));
            s.map(|c| (color::srgb_oetf(c) * 255.0).round() as u8)
        })
        .collect()
}

fn encode_jpeg(width: u32, height: u32, rgb8: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).write_image(rgb8, width, height, image::ExtendedColorType::Rgb8);
    out
}

fn encode_exr(width: u32, height: u32, scene: &[[f32; 3]]) -> Vec<u8> {
    let to709 = color::conversion(Primaries::Rec2020, Primaries::Srgb).map(|r| r.map(|v| v as f32));
    let raw: Vec<f32> = scene
        .iter()
        .flat_map(|p| {
            let c = |i: usize| to709[i][0] * p[0] + to709[i][1] * p[1] + to709[i][2] * p[2];
            [c(0), c(1), c(2), 1.0]
        })
        .collect();
    let image: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_raw(width, height, raw).unwrap_or_default();
    let mut out = Vec::new();
    let _ = image.write_to(&mut Cursor::new(&mut out), image::ImageFormat::OpenExr);
    out
}

fn encode_jxl16(width: u32, height: u32, scene: &[[f32; 3]]) -> Vec<u8> {
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;
    let to709 = color::conversion(Primaries::Rec2020, Primaries::Srgb);
    let raw: Vec<u8> = scene
        .iter()
        .flat_map(|p| color::soft_clip(Primaries::Srgb, color::mul_vec(&to709, p.map(f64::from))).map(|c| (color::srgb_oetf(c) * 65535.0).round() as u16))
        .flat_map(u16::to_ne_bytes)
        .collect();
    let mut out = Vec::new();
    let options = EncoderOptions::new(width as usize, height as usize, ColorSpace::RGB, BitDepth::Sixteen).set_num_threads(8);
    let _ = zune_jpegxl::JxlSimpleEncoder::new(&raw, options).encode(&mut out);
    out
}

// ---------------------------------------------------------------------------------------------
// Tiles, thumbnails, cache

/// Box-downsamples an RGBA f16 image by 2 (f32 accumulation).
#[must_use]
pub fn half_size(width: u32, height: u32, pixels: &[f16]) -> (u32, u32, Vec<f16>) {
    let (w2, h2) = (width.div_ceil(2), height.div_ceil(2));
    let mut out = vec![f16::ZERO; (w2 * h2 * 4) as usize];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let rows = (h2 as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (band, chunk) in out.chunks_mut(rows * w2 as usize * 4).enumerate() {
            scope.spawn(move || {
                for (i, px) in chunk.chunks_exact_mut(4).enumerate() {
                    let x = (i % w2 as usize) as u32;
                    let y = (band * rows + i / w2 as usize) as u32;
                    for c in 0..4 {
                        let mut acc = 0.0f32;
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let (sx, sy) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                            acc += pixels[((sy * width + sx) * 4) as usize + c].to_f32();
                        }
                        px[c] = f16::from_f32(acc * 0.25);
                    }
                }
            });
        }
    });
    (w2, h2, out)
}

/// 512 px tiles for every pyramid level down to one tile. Returns (tile count, bytes).
#[must_use]
pub fn tile_pyramid(width: u32, height: u32, pixels: &[f16]) -> (usize, usize, Vec<Vec<f16>>) {
    const T: u32 = 512;
    let mut tiles = Vec::new();
    let mut level: (u32, u32, std::borrow::Cow<'_, [f16]>) = (width, height, std::borrow::Cow::Borrowed(pixels));
    loop {
        let (w, h, ref px) = level;
        for ty in 0..h.div_ceil(T) {
            for tx in 0..w.div_ceil(T) {
                let mut tile = vec![f16::ZERO; (T * T * 4) as usize];
                let (x0, y0) = (tx * T, ty * T);
                let cw = (w - x0).min(T) as usize;
                for row in 0..(h - y0).min(T) {
                    let src = (((y0 + row) * w + x0) * 4) as usize;
                    let dst = (row * T * 4) as usize;
                    tile[dst..dst + cw * 4].copy_from_slice(&px[src..src + cw * 4]);
                }
                tiles.push(tile);
            }
        }
        if w <= T && h <= T {
            break;
        }
        let (w2, h2, next) = half_size(w, h, px);
        level = (w2, h2, std::borrow::Cow::Owned(next));
    }
    let bytes = tiles.len() * (T * T * 8) as usize;
    (tiles.len(), bytes, tiles)
}

fn thumbnail(width: u32, height: u32, pixels: &[f16], edge: u32) -> (u32, u32, Vec<f16>) {
    let mut level = (width, height, pixels.to_vec());
    while level.0.max(level.1) > edge {
        level = half_size(level.0, level.1, &level.2);
    }
    // Pad to a multiple of 4 for block compression.
    let (w, h) = (level.0.div_ceil(4) * 4, level.1.div_ceil(4) * 4);
    let mut padded = vec![f16::ZERO; (w * h * 4) as usize];
    for y in 0..level.1 {
        let src = (y * level.0 * 4) as usize;
        let dst = (y * w * 4) as usize;
        padded[dst..dst + (level.0 * 4) as usize].copy_from_slice(&level.2[src..src + (level.0 * 4) as usize]);
    }
    (w, h, padded)
}

fn shuffle_bytes(pixels: &[f16]) -> Vec<u8> {
    let bytes: &[u8] = bytemuck::cast_slice(pixels);
    let mut out = Vec::with_capacity(bytes.len());
    out.extend(bytes.iter().step_by(2));
    out.extend(bytes.iter().skip(1).step_by(2));
    out
}

// ---------------------------------------------------------------------------------------------

pub struct BenchConfig {
    pub sizes: Vec<(&'static str, u32, u32, usize)>,
}

#[must_use]
pub fn run(gpu: Option<&Gpu>, quick: bool) -> (Vec<Scenario>, Vec<String>) {
    let mut scenarios = Vec::new();
    let mut notes = Vec::new();
    let sizes: Vec<(&str, u32, u32, usize, usize)> = if quick {
        vec![("2mp", 1732, 1155, 1, 3)]
    } else {
        vec![("2mp", 1732, 1155, 1, 7), ("24mp", 6000, 4000, 1, 7), ("100mp", 12_240, 8_160, 1, 3)]
    };
    for (label, w, h, warmup, samples) in sizes {
        // 2 MP only exists to time AVIF / JXL, whose pure-Rust decoders fail on the 24 MP files.
        let small_only = !quick && label == "2mp";
        eprintln!("generating {label} synthetic scene {w}x{h}");
        let scene = photo_like(w, h);
        let rgb8 = sdr_rgb8(&scene);
        let mut files: Vec<(&str, Vec<u8>)> = if small_only {
            Vec::new()
        } else {
            vec![
                ("png16-cicp-pq", encode_pq_png(w, h, &scene)),
                ("tiff16-p3-icc", encode_p3_tiff(w, h, &scene)),
                ("jpeg8-q90", encode_jpeg(w, h, &rgb8)),
            ]
        };
        if small_only {
            files.push(("jxl16-lossless", encode_jxl16(w, h, &scene)));
            files.push(("avif10-pq-yuv444-q40", avif_from_scene(w, h, &scene)));
        } else if label != "100mp" {
            files.push(("exr-f32", encode_exr(w, h, &scene)));
            files.push(("jxl16-lossless", encode_jxl16(w, h, &scene)));
            files.push(("avif10-pq-yuv444-q40", avif_from_scene(w, h, &scene)));
        }
        drop(rgb8);
        drop(scene);
        let mut working: Option<DecodedImage> = None;
        for (format, bytes) in &files {
            if bytes.is_empty() {
                notes.push(format!("{label} {format}: encoder produced no bytes"));
                continue;
            }
            let decode_fn: fn(&[u8]) -> decode::DecodeResult = match *format {
                "png16-cicp-pq" => decode::decode_png,
                "tiff16-p3-icc" => decode::decode_tiff,
                "exr-f32" => decode::decode_exr,
                "jxl16-lossless" => decode::decode_jxl,
                "avif10-pq-yuv444-q40" => decode::decode_avif,
                _ => decode_jpeg_working,
            };
            let (n, wu) = (samples, warmup);
            let (mut s, result) = measure(&format!("decode-to-f16/{label}/{format}"), wu, n, || decode_fn(bytes));
            s.details = serde_json::json!({
                "fileBytes": bytes.len(),
                "outputBytes": result.as_ref().map_or(0, DecodedImage::byte_len),
                "error": result.as_ref().err(),
            });
            scenarios.push(s);
            if *format == "jpeg8-q90" {
                let (mut s, out) = measure(&format!("decode-today-rgba8/{label}/{format}"), warmup, samples, || {
                    image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).map(|i| decode::todays_rgba8(&i))
                });
                s.details = serde_json::json!({ "fileBytes": bytes.len(), "outputBytes": out.map_or(0, |v| v.len()) });
                scenarios.push(s);
            }
            if *format == "png16-cicp-pq" {
                working = result.ok();
            }
        }
        drop(files);
        if small_only {
            continue;
        }
        let Some(image) = working else { continue };
        let (mut s, pyramid) = measure(&format!("tiles-512-f16-pyramid/{label}"), 1, samples.max(3), || tile_pyramid(image.width, image.height, &image.pixels));
        s.details = serde_json::json!({ "tiles": pyramid.0, "bytes": pyramid.1 });
        scenarios.push(s);
        // f16 + zstd cache: full-resolution buffer and the tile pyramid.
        let raw: &[u8] = bytemuck::cast_slice(&image.pixels);
        for level in [1, 3, 9] {
            let (mut s, compressed) = measure(&format!("zstd-l{level}/{label}/full-f16"), 0, if label == "100mp" { 1 } else { 2 }, || zstd::bulk::compress(raw, level).unwrap_or_default());
            s.details = serde_json::json!({ "inputBytes": raw.len(), "compressedBytes": compressed.len(), "ratio": raw.len() as f64 / compressed.len().max(1) as f64 });
            scenarios.push(s);
            if level == 3 {
                let (mut s, _) = measure(&format!("zstd-decompress-l3/{label}/full-f16"), 0, 2, || zstd::bulk::decompress(&compressed, raw.len()).unwrap_or_default());
                s.details = serde_json::json!({ "compressedBytes": compressed.len() });
                scenarios.push(s);
            }
        }
        let shuffled = shuffle_bytes(&image.pixels);
        let (mut s, compressed) = measure(&format!("zstd-l3-byteshuffle/{label}/full-f16"), 0, 2, || zstd::bulk::compress(&shuffled, 3).unwrap_or_default());
        s.details = serde_json::json!({ "inputBytes": shuffled.len(), "compressedBytes": compressed.len(), "ratio": shuffled.len() as f64 / compressed.len().max(1) as f64 });
        scenarios.push(s);
        drop(shuffled);
        let tile_total: usize = pyramid.2.iter().map(|t| zstd::bulk::compress(bytemuck::cast_slice(t), 3).map_or(0, |c| c.len())).sum();
        notes.push(format!("{label}: 512 px f16 pyramid = {} tiles, {} raw bytes, {} bytes after per-tile zstd-3", pyramid.0, pyramid.1, tile_total));
        drop(pyramid);
        // Thumbnails: BC6H (HDR) and BC7 (SDR) at 256 and 512 px.
        for edge in [256u32, 512] {
            let (tw, th, thumb) = thumbnail(image.width, image.height, &image.pixels, edge);
            let bytes: &[u8] = bytemuck::cast_slice(&thumb);
            let surface = intel_tex_2::RgbaSurface { data: bytes, width: tw, height: th, stride: tw * 8 };
            for (profile, settings) in [
                ("very_fast", intel_tex_2::bc6h::very_fast_settings()),
                ("basic", intel_tex_2::bc6h::basic_settings()),
                ("slow", intel_tex_2::bc6h::slow_settings()),
            ] {
                let (mut s, blocks) = measure(&format!("bc6h-{profile}/{label}/thumb-{edge}"), 1, 10, || intel_tex_2::bc6h::compress_blocks(&settings, &surface));
                let quality = gpu.map(|g| bc6h_error(g, tw, th, &thumb, &blocks));
                s.details = serde_json::json!({ "width": tw, "height": th, "f16Bytes": bytes.len(), "bc6hBytes": blocks.len(), "quality": quality });
                scenarios.push(s);
            }
            // BC7 on the SDR rendition (BT.2390 tone map → sRGB 8-bit).
            let eetf = OutputTransform::Sdr { primaries: Primaries::Srgb, tone_map: Some(Eetf { source_peak_nits: 2000.0, target_peak_nits: 203.0 }) };
            let sdr: Vec<u8> = thumb
                .chunks_exact(4)
                .flat_map(|p| {
                    let o = eetf.reference([p[0].to_f64(), p[1].to_f64(), p[2].to_f64()]);
                    [o[0], o[1], o[2], 1.0].map(|v| (v * 255.0).round() as u8)
                })
                .collect();
            let surface = intel_tex_2::RgbaSurface { data: &sdr, width: tw, height: th, stride: tw * 4 };
            for (profile, settings) in [("opaque_fast", intel_tex_2::bc7::opaque_fast_settings()), ("opaque_basic", intel_tex_2::bc7::opaque_basic_settings())] {
                let (mut s, blocks) = measure(&format!("bc7-{profile}/{label}/thumb-{edge}"), 1, 10, || intel_tex_2::bc7::compress_blocks(&settings, &surface));
                s.details = serde_json::json!({ "width": tw, "height": th, "rgba8Bytes": sdr.len(), "bc7Bytes": blocks.len() });
                scenarios.push(s);
            }
            let raw: &[u8] = bytemuck::cast_slice(&thumb);
            let z = zstd::bulk::compress(raw, 3).map_or(0, |c| c.len());
            notes.push(format!("{label}: thumbnail {tw}x{th} f16 {} B, f16+zstd-3 {z} B", raw.len()));
        }
    }
    (scenarios, notes)
}

fn decode_jpeg_working(bytes: &[u8]) -> decode::DecodeResult {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    let (w, h) = (image.width(), image.height());
    let pixels = decode::to_working_rgb8(&image.into_rgb8().into_raw(), decode::Transfer::Srgb, Primaries::Srgb);
    Ok(DecodedImage {
        width: w,
        height: h,
        pixels,
        source: crate::contract::SourceEncoding {
            codec: "jpeg",
            bits_per_sample: 8,
            float_samples: false,
            signal: crate::contract::ColorSignal::Assumed { reason: "sRGB" },
            content_peak_nits: None,
        },
        working: DecodedImage::working_description(1.0),
        gain_map: None,
    })
}

fn avif_from_scene(w: u32, h: u32, scene: &[[f32; 3]]) -> Vec<u8> {
    let signal = scene.iter().map(|p| p.map(|c| color::pq_inverse_eotf(f64::from(c) * color::REFERENCE_WHITE_NITS)));
    crate::fixtures::avif10_raster(w, h, signal, 16, false, 40)
}

/// BC6H decoded by the GPU vs the f16 source, both rendered as scRGB.
fn bc6h_error(gpu: &Gpu, w: u32, h: u32, source: &[f16], blocks: &[u8]) -> serde_json::Value {
    if !gpu.bc_supported {
        return serde_json::json!("BC unsupported on adapter");
    }
    let t = OutputTransform::ScRgb { sdr_white_nits: 203.0 };
    let reference = gpu.render(w, h, source, t, Target::Rgba16Float);
    let decoded = gpu.render_bc6h(w, h, blocks, t, Target::Rgba16Float);
    let mut de = Vec::with_capacity(reference.len());
    let mut lum = Vec::with_capacity(reference.len());
    for (a, b) in reference.iter().zip(&decoded) {
        let xa = t.decode_to_xyz([a[0], a[1], a[2]]);
        let xb = t.decode_to_xyz([b[0], b[1], b[2]]);
        de.push(color::delta_e2000(color::xyz_to_lab(xa), color::xyz_to_lab(xb)));
        if xa[1] > 1e-3 {
            lum.push((xb[1] - xa[1]).abs() / xa[1]);
        }
    }
    de.sort_by(f64::total_cmp);
    lum.sort_by(f64::total_cmp);
    serde_json::json!({
        "deltaE2000P50": quantile(&de, 0.5), "deltaE2000P95": quantile(&de, 0.95), "deltaE2000P99": quantile(&de, 0.99), "deltaE2000Max": de.last(),
        "relLuminanceP95": quantile(&lum, 0.95), "relLuminanceMax": lum.last(),
    })
}
