//! Decoders that end in the working space (linear Rec.2020 f16) instead of `to_rgba8()`.
//!
//! Each path keeps the codec's native precision until the single f32 → f16 store.

use std::io::Cursor;

use half::f16;
use image::{DynamicImage, ImageDecoder};
use moxcms::{ColorProfile, Layout, RenderingIntent, ToneReprCurve, TransformOptions};

use crate::color::{self, HLG_NOMINAL_PEAK_NITS, Primaries, REFERENCE_WHITE_NITS, Rgb};
use crate::contract::{ColorSignal, DecodedImage, SourceEncoding};
use crate::gainmap::{self, GainMap, GainMapMetadata};

pub type DecodeResult = Result<DecodedImage, String>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transfer {
    Srgb,
    Linear,
    /// BT.1886 with zero black level (CICP 1, 6, 14, 15 as display-referred stills).
    Gamma24,
    Pq,
    Hlg,
}

impl Transfer {
    #[must_use]
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            13 => Some(Self::Srgb),
            8 => Some(Self::Linear),
            1 | 6 | 14 | 15 => Some(Self::Gamma24),
            16 => Some(Self::Pq),
            18 => Some(Self::Hlg),
            _ => None,
        }
    }
}

/// Signal (0..1) → relative linear light (1.0 = 203 cd/m² for PQ/HLG) in the source primaries.
#[must_use]
pub fn signal_to_linear(transfer: Transfer, primaries: Primaries, rgb: Rgb) -> Rgb {
    match transfer {
        Transfer::Srgb => rgb.map(color::srgb_eotf),
        Transfer::Linear => rgb,
        Transfer::Gamma24 => rgb.map(|v| v.max(0.0).powf(2.4)),
        Transfer::Pq => rgb.map(|v| color::pq_eotf_nits(v) / REFERENCE_WHITE_NITS),
        Transfer::Hlg => {
            // The HLG OOTF is defined on Rec.2020 luminance; other primaries are converted first.
            let m = color::conversion(primaries, Primaries::Rec2020);
            let back = color::conversion(Primaries::Rec2020, primaries);
            let nits = color::hlg_to_display_nits(color::mul_vec(&m, rgb), HLG_NOMINAL_PEAK_NITS);
            color::mul_vec(&back, nits.map(|c| c / REFERENCE_WHITE_NITS))
        }
    }
}

/// Converts normalised RGBA signal samples to the working space using all cores.
/// `lut16` short-circuits per-channel transfers for ≤16-bit integer sources.
fn to_working(width: u32, height: u32, rgba: &[f32], transfer: Transfer, primaries: Primaries) -> Vec<f16> {
    let m = color::conversion(primaries, Primaries::Rec2020);
    let mf: [[f32; 3]; 3] = m.map(|row| row.map(|v| v as f32));
    let per_channel = transfer != Transfer::Hlg;
    let mut out = vec![f16::ZERO; rgba.len()];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let rows_per = (height as usize).div_ceil(threads).max(1);
    let stride = width as usize * 4;
    // A 4096-entry table would lose precision; transfers are evaluated directly in f32.
    let tf = move |v: f32| -> f32 {
        match transfer {
            Transfer::Srgb => {
                let a = v.abs();
                (if a <= 0.040_45 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) }).copysign(v)
            }
            Transfer::Linear => v,
            Transfer::Gamma24 => v.max(0.0).powf(2.4),
            Transfer::Pq => (color::pq_eotf_nits(f64::from(v)) / REFERENCE_WHITE_NITS) as f32,
            Transfer::Hlg => v,
        }
    };
    std::thread::scope(|scope| {
        for (src, dst) in rgba.chunks(rows_per * stride).zip(out.chunks_mut(rows_per * stride)) {
            scope.spawn(move || {
                for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                    let lin = if per_channel {
                        [tf(s[0]), tf(s[1]), tf(s[2])]
                    } else {
                        let l = signal_to_linear(transfer, primaries, [f64::from(s[0]), f64::from(s[1]), f64::from(s[2])]);
                        l.map(|v| v as f32)
                    };
                    for c in 0..3 {
                        let v = mf[c][0] * lin[0] + mf[c][1] * lin[1] + mf[c][2] * lin[2];
                        d[c] = f16::from_f32(v);
                    }
                    d[3] = f16::from_f32(s[3]);
                }
            });
        }
    });
    out
}

/// 16-bit integer fast path: per-channel transfer through a 65 536-entry table, no f32 copy of
/// the whole image (peak memory = source u16 buffer + f16 output).
#[must_use]
pub fn to_working_u16(width: u32, height: u32, rgba: &[u16], transfer: Transfer, primaries: Primaries) -> Vec<f16> {
    if transfer == Transfer::Hlg {
        let f: Vec<f32> = rgba.iter().map(|v| f32::from(*v) / 65535.0).collect();
        return to_working(width, height, &f, transfer, primaries);
    }
    let lut: Vec<f32> = (0..=65535u32)
        .map(|v| signal_to_linear(transfer, primaries, [f64::from(v) / 65535.0; 3])[0] as f32)
        .collect();
    let m = color::conversion(primaries, Primaries::Rec2020).map(|row| row.map(|v| v as f32));
    let mut out = vec![f16::ZERO; rgba.len()];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let chunk = (rgba.len() / 4).div_ceil(threads).max(1) * 4;
    std::thread::scope(|scope| {
        for (src, dst) in rgba.chunks(chunk).zip(out.chunks_mut(chunk)) {
            let (lut, m) = (&lut, &m);
            scope.spawn(move || {
                for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                    let l = [lut[usize::from(s[0])], lut[usize::from(s[1])], lut[usize::from(s[2])]];
                    for c in 0..3 {
                        d[c] = f16::from_f32(m[c][0] * l[0] + m[c][1] * l[1] + m[c][2] * l[2]);
                    }
                    d[3] = f16::from_f32(f32::from(s[3]) / 65535.0);
                }
            });
        }
    });
    out
}

/// 8-bit RGB fast path (JPEG): 256-entry table, writes RGBA f16 directly.
#[must_use]
pub fn to_working_rgb8(rgb: &[u8], transfer: Transfer, primaries: Primaries) -> Vec<f16> {
    let lut: Vec<f32> = (0..=255u32).map(|v| signal_to_linear(transfer, primaries, [f64::from(v) / 255.0; 3])[0] as f32).collect();
    let m = color::conversion(primaries, Primaries::Rec2020).map(|row| row.map(|v| v as f32));
    let pixels = rgb.len() / 3;
    let mut out = vec![f16::ZERO; pixels * 4];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let per = pixels.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (src, dst) in rgb.chunks(per * 3).zip(out.chunks_mut(per * 4)) {
            let (lut, m) = (&lut, &m);
            scope.spawn(move || {
                for (s, d) in src.chunks_exact(3).zip(dst.chunks_exact_mut(4)) {
                    let l = [lut[usize::from(s[0])], lut[usize::from(s[1])], lut[usize::from(s[2])]];
                    for c in 0..3 {
                        d[c] = f16::from_f32(m[c][0] * l[0] + m[c][1] * l[1] + m[c][2] * l[2]);
                    }
                    d[3] = f16::ONE;
                }
            });
        }
    });
    out
}

fn peak_relative(pixels: &[f16]) -> f32 {
    pixels
        .chunks_exact(4)
        .map(|p| 0.2627 * p[0].to_f32() + 0.678 * p[1].to_f32() + 0.0593 * p[2].to_f32())
        .fold(0.0, f32::max)
}

fn finish(width: u32, height: u32, pixels: Vec<f16>, source: SourceEncoding, gain_map: Option<GainMap>) -> DecodedImage {
    let working = DecodedImage::working_description(peak_relative(&pixels));
    DecodedImage { width, height, pixels, source, working, gain_map }
}

fn icc_signal(icc: &[u8]) -> ColorSignal {
    let matrix_shaper = ColorProfile::new_from_slice(icc).is_ok_and(|p| p.is_matrix_shaper());
    ColorSignal::Icc {
        bytes: icc.len(),
        blake3_prefix: format!("{:016x}", fxhash(icc)),
        matrix_shaper,
    }
}

/// Tiny non-cryptographic hash so artifacts can identify profiles without embedding them.
fn fxhash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// Matrix-shaper ICC on 16-bit samples: per-channel 65 536-entry TRC tables from moxcms'
/// evaluators + the PCS matrix, no f32 copy of the image (None for LUT-based profiles).
fn icc_matrix_shaper_u16(icc: &[u8], w: u32, h: u32, image: &DynamicImage) -> Option<Vec<f16>> {
    let src = ColorProfile::new_from_slice(icc).ok().filter(ColorProfile::is_matrix_shaper)?;
    let lut = |trc: &Option<ToneReprCurve>| -> Option<Vec<f32>> {
        let eval = trc.as_ref()?.make_linear_evaluator().ok()?;
        Some((0..=65535u32).map(|v| eval.evaluate_value(v as f32 / 65535.0)).collect())
    };
    let luts = [lut(&src.red_trc)?, lut(&src.green_trc)?, lut(&src.blue_trc)?];
    let m = src.transform_matrix(&linear_rec2020_profile()).v.map(|r| r.map(|v| v as f32));
    let owned;
    let rgba: &[u16] = match image {
        DynamicImage::ImageRgba16(buffer) => buffer.as_raw(),
        other => {
            owned = other.to_rgba16().into_raw();
            &owned
        }
    };
    let mut out = vec![f16::ZERO; rgba.len()];
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let chunk = (rgba.len() / 4).div_ceil(threads).max(1) * 4;
    std::thread::scope(|scope| {
        for (src, dst) in rgba.chunks(chunk).zip(out.chunks_mut(chunk)) {
            let (luts, m) = (&luts, &m);
            scope.spawn(move || {
                for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                    let l = [luts[0][usize::from(s[0])], luts[1][usize::from(s[1])], luts[2][usize::from(s[2])]];
                    for c in 0..3 {
                        d[c] = f16::from_f32(m[c][0] * l[0] + m[c][1] * l[1] + m[c][2] * l[2]);
                    }
                    d[3] = f16::from_f32(f32::from(s[3]) / 65535.0);
                }
            });
        }
    });
    let _ = (w, h);
    Some(out)
}

/// Forces the plain moxcms ICC → linear Rec.2020 transform (to measure its clamping).
pub static FULL_MOXCMS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Linear Rec.2020 destination profile for moxcms (identity TRC).
#[must_use]
pub fn linear_rec2020_profile() -> ColorProfile {
    let mut p = ColorProfile::new_bt2020();
    let linear = ToneReprCurve::Lut(Vec::new());
    p.red_trc = Some(linear.clone());
    p.green_trc = Some(linear.clone());
    p.blue_trc = Some(linear);
    p
}

/// ICC → linear Rec.2020 through moxcms' f32 pipeline. Returns RGBA f32 relative linear.
///
/// # Errors
/// Fails when the profile cannot be parsed or transformed.
pub fn icc_to_linear_rec2020(icc: &[u8], rgba: &[f32]) -> Result<Vec<f32>, String> {
    let src = ColorProfile::new_from_slice(icc).map_err(|e| format!("ICC parse: {e:?}"))?;
    if src.is_matrix_shaper() && !FULL_MOXCMS.load(std::sync::atomic::Ordering::Relaxed) {
        // moxcms clamps its output to the destination gamut (P3 red is 0.0012 outside Rec.2020):
        // linearise with moxcms' own TRC evaluators, then apply the PCS matrix unclamped.
        let eval = |trc: &Option<ToneReprCurve>| {
            trc.as_ref().ok_or("matrix-shaper profile without TRC".to_owned())?.make_linear_evaluator().map_err(|e| format!("ICC TRC: {e:?}"))
        };
        let curves = [eval(&src.red_trc)?, eval(&src.green_trc)?, eval(&src.blue_trc)?];
        let mut linear = rgba.to_vec();
        for px in linear.chunks_exact_mut(4) {
            for c in 0..3 {
                px[c] = curves[c].evaluate_value(px[c]);
            }
        }
        let m = src.transform_matrix(&linear_rec2020_profile()).v.map(|r| r.map(|v| v as f32));
        for px in linear.chunks_exact_mut(4) {
            let (r, g, b) = (px[0], px[1], px[2]);
            for c in 0..3 {
                px[c] = m[c][0] * r + m[c][1] * g + m[c][2] * b;
            }
        }
        return Ok(linear);
    }
    let dst = linear_rec2020_profile();
    let options = TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        ..TransformOptions::default()
    };
    let transform = src
        .create_transform_f32(Layout::Rgba, &dst, Layout::Rgba, options)
        .map_err(|e| format!("ICC transform: {e:?}"))?;
    let mut out = vec![0.0f32; rgba.len()];
    transform.transform(rgba, &mut out).map_err(|e| format!("ICC apply: {e:?}"))?;
    Ok(out)
}

fn dynamic_to_f32(image: &DynamicImage) -> (Vec<f32>, u8, bool) {
    match image {
        DynamicImage::ImageRgba32F(_) | DynamicImage::ImageRgb32F(_) => (image.to_rgba32f().into_raw(), 32, true),
        DynamicImage::ImageLuma16(_) | DynamicImage::ImageLumaA16(_) | DynamicImage::ImageRgb16(_) | DynamicImage::ImageRgba16(_) => {
            (image.to_rgba16().into_raw().iter().map(|v| f32::from(*v) / 65535.0).collect(), 16, false)
        }
        _ => (image.to_rgba8().into_raw().iter().map(|v| f32::from(*v) / 255.0).collect(), 8, false),
    }
}

// ---------------------------------------------------------------------------------------------
// PNG (cICP chunk, iCCP, or sRGB default)

/// Returns the cICP payload `[primaries, transfer, matrix, full_range]` when present.
#[must_use]
pub fn png_cicp(bytes: &[u8]) -> Option<[u8; 4]> {
    let mut pos = 8;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        if kind == b"cICP" && len == 4 {
            return bytes.get(pos + 8..pos + 12)?.try_into().ok();
        }
        if kind == b"IDAT" || kind == b"IEND" {
            return None;
        }
        pos += 12 + len;
    }
    None
}

/// # Errors
/// Fails on malformed PNG or unsupported signalling.
pub fn decode_png(bytes: &[u8]) -> DecodeResult {
    let cicp = png_cicp(bytes);
    let mut decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    decoder.set_limits(image::Limits::no_limits()).map_err(|e| e.to_string())?;
    let icc = decoder.icc_profile().map_err(|e| e.to_string())?;
    let image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let (w, h) = (image.width(), image.height());
    if let Some([p, t, m, full]) = cicp {
        let primaries = Primaries::from_cicp(p).ok_or(format!("unsupported cICP primaries {p}"))?;
        let transfer = Transfer::from_cicp(t).ok_or(format!("unsupported cICP transfer {t}"))?;
        let bits = if matches!(image, DynamicImage::ImageRgba16(_) | DynamicImage::ImageRgb16(_) | DynamicImage::ImageLuma16(_) | DynamicImage::ImageLumaA16(_)) { 16 } else { 8 };
        let rgba16 = match image {
            DynamicImage::ImageRgba16(buffer) => buffer.into_raw(),
            other => other.into_rgba16().into_raw(),
        };
        let pixels = to_working_u16(w, h, &rgba16, transfer, primaries);
        let float = false;
        let signal = ColorSignal::Cicp { primaries: p, transfer: t, matrix: m, full_range: full == 1 };
        let source = SourceEncoding { codec: "png", bits_per_sample: bits, float_samples: float, signal, content_peak_nits: None };
        return Ok(finish(w, h, pixels, source, None));
    }
    let (samples, bits, float) = dynamic_to_f32(&image);
    if let Some(icc) = icc {
        return finish_icc("png", w, h, &samples, bits, float, &icc);
    }
    let pixels = to_working(w, h, &samples, Transfer::Srgb, Primaries::Srgb);
    let signal = ColorSignal::Assumed { reason: "no cICP/iCCP: sRGB" };
    Ok(finish(w, h, pixels, SourceEncoding { codec: "png", bits_per_sample: bits, float_samples: float, signal, content_peak_nits: None }, None))
}

fn finish_icc(codec: &'static str, w: u32, h: u32, samples: &[f32], bits: u8, float: bool, icc: &[u8]) -> DecodeResult {
    let linear = icc_to_linear_rec2020(icc, samples)?;
    let pixels = linear.iter().map(|v| f16::from_f32(*v)).collect();
    let source = SourceEncoding { codec, bits_per_sample: bits, float_samples: float, signal: icc_signal(icc), content_peak_nits: None };
    Ok(finish(w, h, pixels, source, None))
}

/// # Errors
/// Fails on malformed TIFF.
pub fn decode_tiff(bytes: &[u8]) -> DecodeResult {
    let mut decoder = image::codecs::tiff::TiffDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    decoder.set_limits(image::Limits::no_limits()).map_err(|e| e.to_string())?;
    let icc = decoder.icc_profile().map_err(|e| e.to_string())?;
    let image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let (w, h) = (image.width(), image.height());
    if let (Some(icc), DynamicImage::ImageRgba16(_) | DynamicImage::ImageRgb16(_), false) =
        (icc.as_ref(), &image, FULL_MOXCMS.load(std::sync::atomic::Ordering::Relaxed))
        && let Some(pixels) = icc_matrix_shaper_u16(icc, w, h, &image)
    {
        let source = SourceEncoding { codec: "tiff", bits_per_sample: 16, float_samples: false, signal: icc_signal(icc), content_peak_nits: None };
        return Ok(finish(w, h, pixels, source, None));
    }
    let (samples, bits, float) = dynamic_to_f32(&image);
    if let Some(icc) = icc {
        return finish_icc("tiff", w, h, &samples, bits, float, &icc);
    }
    let pixels = to_working(w, h, &samples, Transfer::Srgb, Primaries::Srgb);
    let signal = ColorSignal::Assumed { reason: "no ICC: sRGB" };
    Ok(finish(w, h, pixels, SourceEncoding { codec: "tiff", bits_per_sample: bits, float_samples: float, signal, content_peak_nits: None }, None))
}

/// TIFF through the plain moxcms ICC → linear Rec.2020 transform (measures its gamut clamp).
///
/// # Errors
/// Fails on malformed TIFF.
pub fn decode_tiff_full_moxcms(bytes: &[u8]) -> DecodeResult {
    FULL_MOXCMS.store(true, std::sync::atomic::Ordering::Relaxed);
    let result = decode_tiff(bytes);
    FULL_MOXCMS.store(false, std::sync::atomic::Ordering::Relaxed);
    result
}

/// OpenEXR through `image`: scene-linear, Rec.709 primaries assumed (the `chromaticities`
/// attribute is not surfaced by `image`), 1.0 = reference white.
///
/// # Errors
/// Fails on malformed EXR.
pub fn decode_exr(bytes: &[u8]) -> DecodeResult {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::OpenExr);
    reader.no_limits();
    let image = reader.decode().map_err(|e| e.to_string())?;
    let (w, h) = (image.width(), image.height());
    let samples = image.into_rgba32f().into_raw();
    let pixels = to_working(w, h, &samples, Transfer::Linear, Primaries::Srgb);
    let signal = ColorSignal::Assumed { reason: "EXR: linear Rec.709, chromaticities attribute not read" };
    Ok(finish(w, h, pixels, SourceEncoding { codec: "exr", bits_per_sample: 32, float_samples: true, signal, content_peak_nits: None }, None))
}

/// JPEG XL through jxl-oxide, asking its CMS for linear BT.2100 primaries directly (f32 output).
///
/// # Errors
/// Fails on malformed JXL.
pub fn decode_jxl(bytes: &[u8]) -> DecodeResult {
    use jxl_oxide::color::{ColourSpace, EnumColourEncoding, Primaries as JxlPrimaries, TransferFunction, WhitePoint};
    let mut image = jxl_oxide::JxlImage::builder()
        .read(Cursor::new(bytes))
        .map_err(|e| e.to_string())?;
    image.set_cms(jxl_oxide::Moxcms);
    let bits = image.image_header().metadata.bit_depth.bits_per_sample() as u8;
    image.request_color_encoding(EnumColourEncoding {
        colour_space: ColourSpace::Rgb,
        white_point: WhitePoint::D65,
        primaries: JxlPrimaries::Bt2100,
        tf: TransferFunction::Linear,
        rendering_intent: jxl_oxide::RenderingIntent::Relative,
    });
    let render = image.render_frame(0).map_err(|e| e.to_string())?;
    let fb = render.image_all_channels();
    let (w, h, ch) = (fb.width() as u32, fb.height() as u32, fb.channels());
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in fb.buf().chunks_exact(ch) {
        let alpha = if ch >= 4 { px[3] } else { 1.0 };
        let (r, g, b) = if ch >= 3 { (px[0], px[1], px[2]) } else { (px[0], px[0], px[0]) };
        rgba.extend([r, g, b, alpha].map(f16::from_f32));
    }
    let signal = ColorSignal::Assumed { reason: "JXL colour encoding resolved by jxl-oxide CMS" };
    Ok(finish(w, h, rgba, SourceEncoding { codec: "jxl", bits_per_sample: bits, float_samples: false, signal, content_peak_nits: None }, None))
}

/// AVIF through avif-rust's native planes. `DecodedFrame::to_rgba16()` is *not* used because it
/// tone-maps PQ/HLG to SDR; YUV → RGB and the CICP transfer are applied here instead.
///
/// # Errors
/// Fails on malformed AVIF or unsupported CICP.
pub fn decode_avif(bytes: &[u8]) -> DecodeResult {
    let frame = avif_rust::decode_frame_bytes(bytes).map_err(|e| e.to_string())?;
    let cc = &frame.color_config;
    let nclx = frame.color_information.as_ref().and_then(avif_rust::ColorInformation::nclx);
    let (p, t, m, full) = match (nclx, cc.color_description) {
        (Some(n), _) => (n.color_primaries as u8, n.transfer_characteristics as u8, n.matrix_coefficients as u8, n.full_range_flag),
        (None, Some(d)) => (d.color_primaries, d.transfer_characteristics, d.matrix_coefficients, cc.color_range == avif_rust::av1::ColorRange::Full),
        (None, None) => (1, 13, 6, cc.color_range == avif_rust::av1::ColorRange::Full),
    };
    let primaries = Primaries::from_cicp(p).ok_or(format!("unsupported AVIF primaries {p}"))?;
    let transfer = Transfer::from_cicp(t).ok_or(format!("unsupported AVIF transfer {t}"))?;
    let (kr, kb) = match m {
        1 => (0.2126, 0.0722),
        9 | 10 => (0.2627, 0.0593),
        5 | 6 => (0.299, 0.114),
        0 => (0.0, 0.0),
        _ => return Err(format!("unsupported AVIF matrix {m}")),
    };
    let bd = cc.bit_depth;
    let max = f64::from((1u32 << bd) - 1);
    let fb = &frame.buffers;
    let (w, h) = (fb.width, fb.height);
    let plane = |i: usize| &fb.planes[i];
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let sample = |i: usize| {
                let pl = plane(i);
                let sx = (x >> pl.layout.subsampling_x).min(pl.layout.width - 1);
                let sy = (y >> pl.layout.subsampling_y).min(pl.layout.height - 1);
                f64::from(pl.samples[sy * pl.layout.width + sx])
            };
            let rgb = if cc.monochrome {
                let yv = sample(0);
                let v = if full { yv / max } else { (yv - f64::from(16u32 << (bd - 8))) / f64::from(219u32 << (bd - 8)) };
                [v; 3]
            } else if m == 0 {
                [sample(2) / max, sample(0) / max, sample(1) / max]
            } else {
                let (yv, u, v) = (sample(0), sample(1), sample(2));
                let half = f64::from(1u32 << (bd - 1));
                let (yn, un, vn) = if full {
                    (yv / max, (u - half) / max, (v - half) / max)
                } else {
                    let s = f64::from(1u32 << (bd - 8));
                    ((yv - 16.0 * s) / (219.0 * s), (u - half) / (224.0 * s), (v - half) / (224.0 * s))
                };
                let kg = 1.0 - kr - kb;
                let r = yn + 2.0 * (1.0 - kr) * vn;
                let b = yn + 2.0 * (1.0 - kb) * un;
                let g = (yn - kr * r - kb * b) / kg;
                [r, g, b]
            };
            let alpha = if fb.planes.len() > 3 { sample(3) / max } else { 1.0 };
            rgba.extend([rgb[0], rgb[1], rgb[2], alpha].map(|v| v.clamp(0.0, 1.0) as f32));
        }
    }
    let pixels = to_working(w as u32, h as u32, &rgba, transfer, primaries);
    let signal = ColorSignal::Cicp { primaries: p, transfer: t, matrix: m, full_range: full };
    Ok(finish(w as u32, h as u32, pixels, SourceEncoding { codec: "avif", bits_per_sample: bd, float_samples: false, signal, content_peak_nits: None }, None))
}

/// JPEG 2000 through hayro's f32 component samples (the `Bitmap` API is 8-bit only).
///
/// # Errors
/// Fails on malformed codestreams.
pub fn decode_jpeg2000(bytes: &[u8]) -> DecodeResult {
    let settings = hayro_jpeg2000::DecodeSettings::default();
    let image = hayro_jpeg2000::Image::new(bytes, &settings).map_err(|e| format!("{e:?}"))?;
    let (w, h) = (image.width(), image.height());
    let mut ctx = hayro_jpeg2000::DecoderContext::default();
    let decoded = image.decode(&mut ctx).map_err(|e| format!("{e:?}"))?;
    let comps = decoded.components();
    let bits = comps[0].bit_depth();
    let max = ((1u32 << bits) - 1) as f32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) as usize {
        let c = |k: usize| comps[k.min(comps.len() - 1)].samples()[i] / max;
        let a = if comps.len() >= 4 { c(3) } else { 1.0 };
        rgba.extend([c(0), c(1), c(2), a]);
    }
    let pixels = to_working(w, h, &rgba, Transfer::Srgb, Primaries::Srgb);
    let signal = ColorSignal::Assumed { reason: "JP2 colr enumerated sRGB / none" };
    Ok(finish(w, h, pixels, SourceEncoding { codec: "jpeg2000", bits_per_sample: bits, float_samples: false, signal, content_peak_nits: None }, None))
}

/// Ultra HDR / ISO 21496-1 JPEG: base decoded to the working space, gain map attached.
/// `display_headroom_log2` = None keeps the base; Some(h) bakes the alternate for that headroom.
///
/// # Errors
/// Fails when the primary or gain-map JPEG cannot be decoded.
pub fn decode_gain_map_jpeg(bytes: &[u8], display_headroom_log2: Option<f64>) -> DecodeResult {
    let (offset, primary, secondary) = gainmap::find_gain_map_jpeg(bytes).ok_or("no gain map JPEG found")?;
    let metadata = match &secondary.iso {
        Some(iso) if iso.len() > 8 => GainMapMetadata::parse_iso(iso, false)?,
        _ => secondary
            .xmp
            .as_deref()
            .and_then(GainMapMetadata::parse_hdrgm_xmp)
            .ok_or("gain map metadata not understood")?,
    };
    let base = image::load_from_memory_with_format(&bytes[..primary.end], image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    let (w, h) = (base.width(), base.height());
    let base_rgba: Vec<f32> = base.to_rgba8().into_raw().iter().map(|v| f32::from(*v) / 255.0).collect();
    // Base primaries: ICC when present (matrix-shaper Display P3 on Apple files), else sRGB.
    let base_primaries = primary.icc.as_deref().map_or(Primaries::Srgb, guess_primaries_from_icc);
    let base_linear: Vec<[f64; 4]> = base_rgba
        .chunks_exact(4)
        .map(|p| {
            let l = [p[0], p[1], p[2]].map(|v| color::srgb_eotf(f64::from(v)));
            [l[0], l[1], l[2], f64::from(p[3])]
        })
        .collect();
    let map_image = image::load_from_memory_with_format(&bytes[offset..secondary.end], image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    let multichannel = metadata.channels.len() == 3;
    let (mw, mh) = (map_image.width(), map_image.height());
    let samples: Vec<f16> = if multichannel {
        map_image.to_rgb8().into_raw().iter().map(|v| f16::from_f32(f32::from(*v) / 255.0)).collect()
    } else {
        map_image.to_luma8().into_raw().iter().map(|v| f16::from_f32(f32::from(*v) / 255.0)).collect()
    };
    let map = GainMap {
        width: mw,
        height: mh,
        channels: if multichannel { 3 } else { 1 },
        samples,
        metadata,
        application_primaries: base_primaries,
    };
    let pixels = match display_headroom_log2 {
        Some(hd) => gainmap::apply(&base_linear, w, h, &map, hd),
        None => gainmap::apply(&base_linear, w, h, &map, f64::NEG_INFINITY),
    };
    let signal = primary.icc.as_deref().map_or(ColorSignal::Assumed { reason: "JPEG without ICC: sRGB" }, icc_signal);
    let source = SourceEncoding { codec: "jpeg+gainmap", bits_per_sample: 8, float_samples: false, signal, content_peak_nits: None };
    Ok(finish(w, h, pixels, source, Some(map)))
}

/// Picks the closest built-in primaries for a matrix-shaper ICC profile (enough for gain-map
/// application; the ICC path proper goes through moxcms).
#[must_use]
pub fn guess_primaries_from_icc(icc: &[u8]) -> Primaries {
    let Ok(profile) = ColorProfile::new_from_slice(icc) else { return Primaries::Srgb };
    let red_x = profile.red_colorant.x;
    let candidates = [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020];
    candidates
        .into_iter()
        .min_by(|a, b| {
            let da = (ColorProfile::new_from_cicp_primaries(*a).red_colorant.x - red_x).abs();
            let db = (ColorProfile::new_from_cicp_primaries(*b).red_colorant.x - red_x).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(Primaries::Srgb)
}

trait FromPrimaries {
    fn new_from_cicp_primaries(p: Primaries) -> ColorProfile;
}

impl FromPrimaries for ColorProfile {
    fn new_from_cicp_primaries(p: Primaries) -> ColorProfile {
        match p {
            Primaries::Srgb => ColorProfile::new_srgb(),
            Primaries::DisplayP3 => ColorProfile::new_display_p3(),
            Primaries::Rec2020 => ColorProfile::new_bt2020(),
        }
    }
}

/// "Today's" pipeline for comparison: decode → `to_rgba8()` (8-bit, display-referred sRGB).
#[must_use]
pub fn todays_rgba8(image: &DynamicImage) -> Vec<u8> {
    image.to_rgba8().into_raw()
}
