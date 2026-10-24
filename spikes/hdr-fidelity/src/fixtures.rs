//! Synthetic fixtures with analytically known values. Nothing here comes from a photo library.

use std::io::Cursor;

use image::{ImageBuffer, ImageEncoder, Rgba};

use crate::color::{self, Primaries, REFERENCE_WHITE_NITS, Rgb};
use crate::decode::Transfer;
use crate::gainmap::{ChannelParams, GainMapMetadata};

pub const PATCH: u32 = 16;
pub const COLUMNS: u32 = 8;

/// One flat patch: the encoded signal written to the file and the exact working-space value.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    pub name: String,
    pub signal: Rgb,
    /// Ground truth, linear Rec.2020 relative (1.0 = 203 cd/m²), from the f64 definition.
    pub truth: Rgb,
}

#[derive(Debug, Clone)]
pub struct Chart {
    pub name: &'static str,
    pub primaries: Primaries,
    pub transfer: Transfer,
    pub patches: Vec<Patch>,
}

impl Chart {
    #[must_use]
    pub fn new(name: &'static str, primaries: Primaries, transfer: Transfer, signals: Vec<(String, Rgb)>) -> Self {
        let to_2020 = color::conversion(primaries, Primaries::Rec2020);
        let patches = signals
            .into_iter()
            .map(|(name, signal)| {
                let linear = crate::decode::signal_to_linear(transfer, primaries, signal);
                Patch { name, signal, truth: color::mul_vec(&to_2020, linear) }
            })
            .collect();
        Self { name, primaries, transfer, patches }
    }

    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let rows = (self.patches.len() as u32).div_ceil(COLUMNS);
        (COLUMNS * PATCH, rows * PATCH)
    }

    /// Centre pixel of patch `i`.
    #[must_use]
    pub fn centre(&self, i: usize) -> (u32, u32) {
        let i = i as u32;
        ((i % COLUMNS) * PATCH + PATCH / 2, (i / COLUMNS) * PATCH + PATCH / 2)
    }

    /// Signal raster (RGBA f64, alpha 1). Pixels outside patches are black.
    #[must_use]
    pub fn raster(&self) -> Vec<[f64; 4]> {
        let (w, h) = self.size();
        let mut out = vec![[0.0, 0.0, 0.0, 1.0]; (w * h) as usize];
        for (i, p) in self.patches.iter().enumerate() {
            let i = i as u32;
            let (x0, y0) = ((i % COLUMNS) * PATCH, (i / COLUMNS) * PATCH);
            for y in y0..y0 + PATCH {
                for x in x0..x0 + PATCH {
                    out[(y * w + x) as usize] = [p.signal[0], p.signal[1], p.signal[2], 1.0];
                }
            }
        }
        out
    }

    #[must_use]
    pub fn rgba16(&self) -> ImageBuffer<Rgba<u16>, Vec<u16>> {
        let (w, h) = self.size();
        let raw = self.raster().iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)).collect();
        ImageBuffer::from_raw(w, h, raw).unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------------------------
// Charts

/// X-Rite ColorChecker Classic, published sRGB (D65) 8-bit approximations, plus a grey ramp.
#[must_use]
pub fn colorchecker_srgb() -> Chart {
    const CC: [(&str, [u8; 3]); 24] = [
        ("dark skin", [115, 82, 68]), ("light skin", [194, 150, 130]), ("blue sky", [98, 122, 157]),
        ("foliage", [87, 108, 67]), ("blue flower", [133, 128, 177]), ("bluish green", [103, 189, 170]),
        ("orange", [214, 126, 44]), ("purplish blue", [80, 91, 166]), ("moderate red", [193, 90, 99]),
        ("purple", [94, 60, 108]), ("yellow green", [157, 188, 64]), ("orange yellow", [224, 163, 46]),
        ("blue", [56, 61, 150]), ("green", [70, 148, 73]), ("red", [175, 54, 60]),
        ("yellow", [231, 199, 31]), ("magenta", [187, 86, 149]), ("cyan", [8, 133, 161]),
        ("white", [243, 243, 242]), ("neutral 8", [200, 200, 200]), ("neutral 6.5", [160, 160, 160]),
        ("neutral 5", [122, 122, 121]), ("neutral 3.5", [85, 85, 85]), ("black", [52, 52, 52]),
    ];
    let mut signals: Vec<(String, Rgb)> = CC.iter().map(|(n, c)| ((*n).to_owned(), c.map(|v| f64::from(v) / 255.0))).collect();
    for g in [0.02, 0.05, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
        signals.push((format!("grey {g}"), [g; 3]));
    }
    Chart::new("colorchecker-srgb", Primaries::Srgb, Transfer::Srgb, signals)
}

/// Saturated Display P3 colours, most of them outside sRGB.
#[must_use]
pub fn wide_gamut_p3() -> Chart {
    let mut signals = Vec::new();
    for (name, c) in [
        ("p3 red", [1.0, 0.0, 0.0]), ("p3 green", [0.0, 1.0, 0.0]), ("p3 blue", [0.0, 0.0, 1.0]),
        ("p3 cyan", [0.0, 1.0, 1.0]), ("p3 magenta", [1.0, 0.0, 1.0]), ("p3 yellow", [1.0, 1.0, 0.0]),
        ("p3 orange", [1.0, 0.5, 0.0]), ("p3 teal", [0.0, 0.6, 0.5]), ("p3 75% red", [0.75, 0.1, 0.1]),
        ("p3 75% green", [0.1, 0.75, 0.1]), ("p3 deep blue", [0.1, 0.1, 0.6]), ("p3 skin", [0.85, 0.6, 0.48]),
        ("p3 white", [1.0, 1.0, 1.0]), ("p3 grey", [0.5, 0.5, 0.5]), ("p3 dark red", [0.3, 0.02, 0.02]),
        ("p3 dark green", [0.02, 0.3, 0.02]),
    ] {
        signals.push((name.to_owned(), c));
    }
    Chart::new("wide-gamut-display-p3", Primaries::DisplayP3, Transfer::Srgb, signals)
}

/// Rec.2020 colours (SDR range, sRGB transfer) — many outside Display P3.
#[must_use]
pub fn wide_gamut_rec2020() -> Chart {
    let signals = [
        ("2020 red", [1.0, 0.0, 0.0]), ("2020 green", [0.0, 1.0, 0.0]), ("2020 blue", [0.0, 0.0, 1.0]),
        ("2020 cyan", [0.0, 1.0, 1.0]), ("2020 magenta", [1.0, 0.0, 1.0]), ("2020 yellow", [1.0, 1.0, 0.0]),
        ("2020 80% red", [0.8, 0.15, 0.1]), ("2020 80% green", [0.15, 0.8, 0.15]), ("2020 laser teal", [0.0, 0.7, 0.55]),
        ("2020 grey", [0.5, 0.5, 0.5]), ("2020 white", [1.0, 1.0, 1.0]), ("2020 skin", [0.8, 0.6, 0.5]),
    ]
    .iter()
    .map(|(n, c)| ((*n).to_owned(), *c))
    .collect();
    Chart::new("wide-gamut-rec2020", Primaries::Rec2020, Transfer::Srgb, signals)
}

pub const PQ_RAMP_NITS: [f64; 16] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 150.0, 203.0, 300.0, 400.0, 500.0, 600.0, 750.0, 900.0, 1000.0];

/// Achromatic PQ ramp 1 → 1000 cd/m² plus a few HDR colours.
#[must_use]
pub fn pq_ramp() -> Chart {
    let mut signals: Vec<(String, Rgb)> =
        PQ_RAMP_NITS.iter().map(|n| (format!("{n} nits"), [color::pq_inverse_eotf(*n); 3])).collect();
    for (name, rgb_nits) in [("pq red 600", [600.0, 40.0, 30.0]), ("pq green 400", [30.0, 400.0, 30.0]), ("pq blue 100", [10.0, 10.0, 100.0]), ("pq warm 800", [800.0, 650.0, 400.0])] {
        signals.push((name.to_owned(), rgb_nits.map(color::pq_inverse_eotf)));
    }
    Chart::new("pq-ramp", Primaries::Rec2020, Transfer::Pq, signals)
}

/// HLG ramp by signal level.
#[must_use]
pub fn hlg_ramp() -> Chart {
    let signals = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.75, 0.8, 0.85, 0.9, 0.95, 1.0]
        .iter()
        .map(|v| (format!("hlg {v}"), [*v; 3]))
        .collect();
    Chart::new("hlg-ramp", Primaries::Rec2020, Transfer::Hlg, signals)
}

/// HDR scene in linear Rec.709 (values above 1 and negative = outside sRGB) for EXR.
#[must_use]
pub fn exr_scene() -> Chart {
    let to709 = color::conversion(Primaries::Rec2020, Primaries::Srgb);
    let mut signals: Vec<(String, Rgb)> = [0.05, 0.18, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0]
        .iter()
        .map(|v| (format!("linear {v}"), [*v; 3]))
        .collect();
    for (name, c) in [("2020 green linear", [0.0, 0.6, 0.0]), ("2020 red x3", [3.0, 0.0, 0.0]), ("sky 2.5", [1.5, 2.0, 2.6])] {
        signals.push((name.to_owned(), color::mul_vec(&to709, c)));
    }
    Chart::new("exr-scene", Primaries::Srgb, Transfer::Linear, signals)
}

// ---------------------------------------------------------------------------------------------
// Writers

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

/// 16-bit PNG with a `cICP` chunk inserted right after IHDR.
#[must_use]
pub fn png16_cicp(chart: &Chart, cicp: [u8; 4]) -> Vec<u8> {
    let mut png = Vec::new();
    let _ = chart.rgba16().write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png);
    let mut chunk = Vec::new();
    chunk.extend_from_slice(&4u32.to_be_bytes());
    chunk.extend_from_slice(b"cICP");
    chunk.extend_from_slice(&cicp);
    chunk.extend_from_slice(&crc32(&chunk[4..]).to_be_bytes());
    let ihdr_end = 8 + 12 + 13;
    png.splice(ihdr_end..ihdr_end, chunk);
    png
}

/// 16-bit TIFF with an embedded ICC profile.
#[must_use]
pub fn tiff16_icc(chart: &Chart, icc: Vec<u8>) -> Vec<u8> {
    let image = chart.rgba16();
    let mut out = Vec::new();
    let mut encoder = image::codecs::tiff::TiffEncoder::new(Cursor::new(&mut out));
    let _ = encoder.set_icc_profile(icc);
    let (w, h) = image.dimensions();
    let bytes: Vec<u8> = image.as_raw().iter().flat_map(|v| v.to_ne_bytes()).collect();
    let _ = encoder.write_image(&bytes, w, h, image::ExtendedColorType::Rgba16);
    out
}

/// 32-bit float EXR (linear, values unclamped).
#[must_use]
pub fn exr(chart: &Chart) -> Vec<u8> {
    let (w, h) = chart.size();
    let raw: Vec<f32> = chart.raster().iter().flat_map(|p| p.map(|v| v as f32)).collect();
    let image: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_raw(w, h, raw).unwrap_or_default();
    let mut out = Vec::new();
    let _ = image.write_to(&mut Cursor::new(&mut out), image::ImageFormat::OpenExr);
    out
}

/// 16-bit lossless JPEG XL through zune-jpegxl (it only signals sRGB, so only SDR charts).
#[must_use]
pub fn jxl16(chart: &Chart) -> Vec<u8> {
    use zune_core::bit_depth::BitDepth;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::EncoderOptions;
    let (w, h) = chart.size();
    let image = chart.rgba16();
    let bytes: Vec<u8> = image.as_raw().iter().flat_map(|v| v.to_ne_bytes()).collect();
    let options = EncoderOptions::new(w as usize, h as usize, ColorSpace::RGBA, BitDepth::Sixteen);
    let mut out = Vec::new();
    let _ = zune_jpegxl::JxlSimpleEncoder::new(&bytes, options).encode(&mut out);
    out
}

/// Display P3 ICC profile bytes (moxcms writer).
#[must_use]
pub fn display_p3_icc() -> Vec<u8> {
    moxcms::ColorProfile::new_display_p3().encode().unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Gain-map chart (Ultra HDR style): SDR base + HDR alternate known exactly.

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GainMapPatch {
    pub name: String,
    /// Linear sRGB-primaries values (1.0 = SDR white).
    pub sdr: Rgb,
    pub hdr: Rgb,
}

pub const GAIN_MAP_ALTERNATE_HEADROOM_LOG2: f64 = 2.0;
pub const GAIN_MAP_OFFSET: f64 = 1.0 / 64.0;

#[must_use]
pub fn gain_map_patches() -> Vec<GainMapPatch> {
    let mut out = Vec::new();
    for (name, hdr) in [
        ("shadow", [0.02, 0.02, 0.02]), ("mid grey", [0.18, 0.18, 0.18]), ("white", [1.0, 1.0, 1.0]),
        ("highlight x2", [2.0, 2.0, 2.0]), ("highlight x3", [3.0, 3.0, 3.0]), ("specular x4", [4.0, 4.0, 4.0]),
        ("warm sun x3.5", [3.5, 2.8, 1.6]), ("sky x1.6", [0.9, 1.2, 1.6]), ("skin", [0.6, 0.38, 0.28]),
        ("foliage", [0.1, 0.2, 0.05]), ("neon red x2", [2.0, 0.2, 0.15]), ("lamp x3", [3.0, 2.4, 1.2]),
    ] {
        // SDR base: luminance-preserving Reinhard-style compression to <= 1 (what a camera would ship).
        let y = color::luminance(Primaries::Srgb, hdr);
        let scale = if y > 0.5 { (0.5 + (y - 0.5) / (1.0 + (y - 0.5) / 0.5)) / y } else { 1.0 };
        let sdr = hdr.map(|c| (c * scale).min(1.0));
        out.push(GainMapPatch { name: name.to_owned(), sdr, hdr });
    }
    out
}

/// Single-channel (luminance) metadata spanning the chart's gains.
#[must_use]
pub fn gain_map_metadata(patches: &[GainMapPatch]) -> GainMapMetadata {
    let gains: Vec<f64> = patches.iter().map(|p| luminance_gain(p)).collect();
    let min = gains.iter().copied().fold(f64::INFINITY, f64::min).min(0.0);
    let max = gains.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    GainMapMetadata {
        base_hdr_headroom: 0.0,
        alternate_hdr_headroom: GAIN_MAP_ALTERNATE_HEADROOM_LOG2,
        use_base_colour_space: true,
        channels: vec![ChannelParams {
            gain_map_min: min,
            gain_map_max: max,
            gamma: 1.0,
            base_offset: GAIN_MAP_OFFSET,
            alternate_offset: GAIN_MAP_OFFSET,
        }],
    }
}

/// log2 gain of the patch's luminance (single-channel map); per-channel deviations are part of the
/// expected error of a luminance map and are reported separately.
#[must_use]
pub fn luminance_gain(p: &GainMapPatch) -> f64 {
    let ys = color::luminance(Primaries::Srgb, p.sdr);
    let yh = color::luminance(Primaries::Srgb, p.hdr);
    ((yh + GAIN_MAP_OFFSET) / (ys + GAIN_MAP_OFFSET)).log2()
}

/// Exact alternate the *metadata* describes at `weight` (truth for a luminance gain map).
#[must_use]
pub fn gain_map_truth(p: &GainMapPatch, weight: f64) -> Rgb {
    let g = luminance_gain(p);
    p.sdr.map(|c| (c + GAIN_MAP_OFFSET) * (g * weight).exp2() - GAIN_MAP_OFFSET)
}

/// Ultra HDR JPEG with the chart: 8-bit sRGB base + 8-bit luminance gain map at full resolution.
#[must_use]
pub fn ultra_hdr_jpeg(patches: &[GainMapPatch], quality: u8) -> Vec<u8> {
    let metadata = gain_map_metadata(patches);
    let rows = (patches.len() as u32).div_ceil(COLUMNS);
    let (w, h) = (COLUMNS * PATCH, rows * PATCH);
    let mut base = image::RgbImage::new(w, h);
    let mut map = image::GrayImage::new(w, h);
    let p0 = metadata.channels[0];
    for (i, p) in patches.iter().enumerate() {
        let i = i as u32;
        let (x0, y0) = ((i % COLUMNS) * PATCH, (i / COLUMNS) * PATCH);
        let base_px = image::Rgb(p.sdr.map(|c| (color::srgb_oetf(c) * 255.0).round() as u8));
        let encoded = (luminance_gain(p) - p0.gain_map_min) / (p0.gain_map_max - p0.gain_map_min);
        let map_px = image::Luma([(encoded.clamp(0.0, 1.0) * 255.0).round() as u8]);
        for y in y0..y0 + PATCH {
            for x in x0..x0 + PATCH {
                base.put_pixel(x, y, base_px);
                map.put_pixel(x, y, map_px);
            }
        }
    }
    let encode = |img: &image::DynamicImage| {
        let mut out = Vec::new();
        let _ = img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality));
        out
    };
    let primary = encode(&image::DynamicImage::ImageRgb8(base));
    let gain = encode(&image::DynamicImage::ImageLuma8(map));
    crate::gainmap::write_gain_map_jpeg(&primary, &gain, &metadata)
}

/// Ramp for the banding check: linear 0 → `max` over `width` pixels (one row repeated).
#[must_use]
pub fn ramp(width: u32, max: f64) -> Vec<f64> {
    (0..width).map(|x| max * f64::from(x) / f64::from(width - 1)).collect()
}

#[must_use]
pub fn nits_of(relative: f64) -> f64 {
    relative * REFERENCE_WHITE_NITS
}

/// 10-bit 4:4:4 AVIF through rav1e + avif-serialize with explicit CICP (ravif hardcodes sRGB).
/// `identity_matrix`: GBR planes (MC 0) isolate codec precision from YUV conversion.
#[must_use]
pub fn avif10(chart: &Chart, transfer_cicp: u8, identity_matrix: bool, quantizer: usize) -> Vec<u8> {
    let (w, h) = chart.size();
    avif10_raster(w, h, chart.raster().into_iter().map(|p| [p[0], p[1], p[2]]), transfer_cicp, identity_matrix, quantizer)
}

/// Same as `avif10` for an arbitrary raster of RGB signal values (row-major).
#[must_use]
pub fn avif10_raster(w: u32, h: u32, raster: impl Iterator<Item = Rgb>, transfer_cicp: u8, identity_matrix: bool, quantizer: usize) -> Vec<u8> {
    use rav1e::prelude::*;
    let (kr, kb) = (0.2627, 0.0593);
    let mut planes = [vec![0u16; (w * h) as usize], vec![0u16; (w * h) as usize], vec![0u16; (w * h) as usize]];
    for (i, p) in raster.enumerate() {
        let (r, g, b) = (p[0], p[1], p[2]);
        let q = |v: f64| (v * 1023.0).round().clamp(0.0, 1023.0) as u16;
        if identity_matrix {
            planes[0][i] = q(g);
            planes[1][i] = q(b);
            planes[2][i] = q(r);
        } else {
            let y = kr * r + (1.0 - kr - kb) * g + kb * b;
            planes[0][i] = q(y);
            planes[1][i] = q((b - y) / (2.0 * (1.0 - kb)) + 512.0 / 1023.0);
            planes[2][i] = q((r - y) / (2.0 * (1.0 - kr)) + 512.0 / 1023.0);
        }
    }
    let transfer = if transfer_cicp == 18 { TransferCharacteristics::HLG } else { TransferCharacteristics::SMPTE2084 };
    let matrix = if identity_matrix { MatrixCoefficients::Identity } else { MatrixCoefficients::BT2020NCL };
    let cfg = Config::new().with_threads(10).with_encoder_config(EncoderConfig {
        width: w as usize,
        height: h as usize,
        bit_depth: 10,
        chroma_sampling: ChromaSampling::Cs444,
        pixel_range: PixelRange::Full,
        color_description: Some(ColorDescription { color_primaries: ColorPrimaries::BT2020, transfer_characteristics: transfer, matrix_coefficients: matrix }),
        still_picture: true,
        quantizer,
        min_quantizer: quantizer as u8,
        speed_settings: SpeedSettings::from_preset(10),
        tiles: std::env::var("SPIKE_AV1_TILES").ok().and_then(|v| v.parse().ok()).unwrap_or(16),
        ..Default::default()
    });
    let Ok(mut ctx) = cfg.new_context::<u16>() else { return Vec::new() };
    let mut frame = ctx.new_frame();
    for (plane, data) in frame.planes.iter_mut().zip(&planes) {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        plane.copy_from_raw_u8(&bytes, w as usize * 2, 2);
    }
    if ctx.send_frame(frame).is_err() {
        return Vec::new();
    }
    ctx.flush();
    let mut av1 = Vec::new();
    while let Ok(mut packet) = ctx.receive_packet() {
        av1.append(&mut packet.data);
    }
    let mut aviffy = avif_serialize::Aviffy::new();
    aviffy
        .set_color_primaries(avif_serialize::constants::ColorPrimaries::Bt2020)
        .set_transfer_characteristics(if transfer_cicp == 18 {
            avif_serialize::constants::TransferCharacteristics::Hlg
        } else {
            avif_serialize::constants::TransferCharacteristics::Smpte2084
        })
        .set_matrix_coefficients(if identity_matrix {
            avif_serialize::constants::MatrixCoefficients::Rgb
        } else {
            avif_serialize::constants::MatrixCoefficients::Bt2020Ncl
        })
        .set_full_color_range(true)
        .set_chroma_subsampling((false, false));
    aviffy.to_vec(&av1, None, w, h, 10)
}
