//! Accuracy suite: file → decode → f16 working buffer → GPU output transform → readback, compared
//! with the f64 CPU reference computed from the fixture definitions.

use half::f16;

use crate::color::{self, Eetf, Primaries, REFERENCE_WHITE_NITS, Rgb};
use crate::contract::DecodedImage;
use crate::decode;
use crate::fixtures::{self, Chart};
use crate::gpu::{Gpu, Target};
use crate::transform::OutputTransform;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchResult {
    pub name: String,
    pub in_output_gamut: bool,
    /// ΔE2000 of the displayed result vs the ideal output.
    pub delta_e2000: f64,
    /// |Y_got − Y_expected| / Y_expected.
    pub relative_luminance_error: f64,
    pub expected_nits: f64,
    pub got_nits: f64,
    /// ΔE2000 of the decoded working pixel vs truth (decode + f16 storage only).
    pub decode_delta_e2000: f64,
    /// Max |GPU − CPU reference of the same decoded pixel| in output code values.
    pub gpu_vs_cpu: f64,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseResult {
    pub fixture: String,
    pub file: String,
    pub source: crate::contract::SourceEncoding,
    pub transform: OutputTransform,
    pub transform_name: &'static str,
    pub target: &'static str,
    pub in_gamut_patches: usize,
    pub max_delta_e2000: f64,
    pub mean_delta_e2000: f64,
    pub max_relative_luminance_error: f64,
    pub max_decode_delta_e2000: f64,
    pub max_gpu_vs_cpu: f64,
    pub patches: Vec<PatchResult>,
}

fn lab(xyz: Rgb) -> Rgb {
    color::xyz_to_lab(xyz)
}

fn working_xyz(rgb: Rgb) -> Rgb {
    color::mul_vec(&Primaries::Rec2020.to_xyz(), rgb)
}

fn in_gamut(transform: OutputTransform, truth: Rgb) -> bool {
    match transform {
        OutputTransform::Sdr { primaries, tone_map: None } => {
            let v = color::mul_vec(&color::conversion(Primaries::Rec2020, primaries), truth);
            v.iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c))
        }
        OutputTransform::Pq | OutputTransform::Hlg => truth.iter().all(|c| *c >= -1e-6),
        _ => true,
    }
}

/// Evaluates one decoded image (a chart) through one transform/target.
#[must_use]
pub fn evaluate(
    gpu: &Gpu,
    file: &str,
    chart_name: &str,
    patches: &[(String, Rgb, (u32, u32))],
    decoded: &DecodedImage,
    transform: OutputTransform,
    target: Target,
) -> CaseResult {
    let readback = gpu.render(decoded.width, decoded.height, &decoded.pixels, transform, target);
    let mut results = Vec::new();
    for (name, truth, (x, y)) in patches {
        let dec = decoded.pixel(*x, *y);
        let dec_rgb = [dec[0], dec[1], dec[2]];
        let got = readback[(y * decoded.width + x) as usize];
        let got_rgb = [got[0], got[1], got[2]];
        let expected = transform.reference(*truth);
        let expected_xyz = transform.decode_to_xyz(expected);
        let got_xyz = transform.decode_to_xyz(got_rgb);
        let cpu_of_decoded = transform.reference(dec_rgb);
        let gpu_vs_cpu = (0..3).map(|c| (got_rgb[c] - cpu_of_decoded[c]).abs()).fold(0.0, f64::max);
        let (ye, yg) = (expected_xyz[1] * REFERENCE_WHITE_NITS, got_xyz[1] * REFERENCE_WHITE_NITS);
        results.push(PatchResult {
            name: name.clone(),
            in_output_gamut: in_gamut(transform, *truth),
            delta_e2000: color::delta_e2000(lab(expected_xyz), lab(got_xyz)),
            relative_luminance_error: if ye > 1e-9 { (yg - ye).abs() / ye } else { 0.0 },
            expected_nits: ye,
            got_nits: yg,
            decode_delta_e2000: color::delta_e2000(lab(working_xyz(*truth)), lab(working_xyz(dec_rgb))),
            gpu_vs_cpu,
        });
    }
    let considered: Vec<&PatchResult> = results.iter().filter(|p| p.in_output_gamut).collect();
    let n = considered.len().max(1) as f64;
    CaseResult {
        fixture: chart_name.to_owned(),
        file: file.to_owned(),
        source: decoded.source.clone(),
        transform,
        transform_name: transform.name(),
        target: target.name(),
        in_gamut_patches: considered.len(),
        max_delta_e2000: considered.iter().map(|p| p.delta_e2000).fold(0.0, f64::max),
        mean_delta_e2000: considered.iter().map(|p| p.delta_e2000).sum::<f64>() / n,
        max_relative_luminance_error: considered.iter().map(|p| p.relative_luminance_error).fold(0.0, f64::max),
        max_decode_delta_e2000: results.iter().map(|p| p.decode_delta_e2000).fold(0.0, f64::max),
        max_gpu_vs_cpu: results.iter().map(|p| p.gpu_vs_cpu).fold(0.0, f64::max),
        patches: results,
    }
}

#[must_use]
pub fn chart_patches(chart: &Chart) -> Vec<(String, Rgb, (u32, u32))> {
    chart.patches.iter().enumerate().map(|(i, p)| (p.name.clone(), p.truth, chart.centre(i))).collect()
}

pub fn sdr_targets() -> Vec<(OutputTransform, Target)> {
    vec![
        (OutputTransform::Sdr { primaries: Primaries::Srgb, tone_map: None }, Target::Rgba8Unorm),
        (OutputTransform::Sdr { primaries: Primaries::Srgb, tone_map: None }, Target::Rgb10a2Unorm),
        (OutputTransform::Sdr { primaries: Primaries::DisplayP3, tone_map: None }, Target::Rgba8Unorm),
        (OutputTransform::Sdr { primaries: Primaries::DisplayP3, tone_map: None }, Target::Rgb10a2Unorm),
        (OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float),
        (OutputTransform::ExtendedLinearP3 { tone_map: None }, Target::Rgba16Float),
        (OutputTransform::Pq, Target::Rgb10a2Unorm),
        (OutputTransform::Pq, Target::Rgba16Float),
        (OutputTransform::Hlg, Target::Rgb10a2Unorm),
    ]
}

pub fn hdr_targets() -> Vec<(OutputTransform, Target)> {
    vec![
        (OutputTransform::Pq, Target::Rgb10a2Unorm),
        (OutputTransform::Pq, Target::Rgba16Float),
        (OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float),
        (OutputTransform::ExtendedLinearP3 { tone_map: None }, Target::Rgba16Float),
        (OutputTransform::Hlg, Target::Rgb10a2Unorm),
        (
            OutputTransform::ExtendedLinearP3 { tone_map: Some(Eetf { source_peak_nits: 1000.0, target_peak_nits: 406.0 }) },
            Target::Rgba16Float,
        ),
        (
            OutputTransform::Sdr { primaries: Primaries::Srgb, tone_map: Some(Eetf { source_peak_nits: 1000.0, target_peak_nits: 203.0 }) },
            Target::Rgba8Unorm,
        ),
    ]
}

/// Encoded fixture files (name, bytes, decoder) for each chart.
pub struct FixtureFile {
    pub chart: Chart,
    pub file: String,
    pub bytes: Vec<u8>,
    pub decode: fn(&[u8]) -> decode::DecodeResult,
    pub hdr: bool,
}

#[must_use]
pub fn fixture_files() -> Vec<FixtureFile> {
    let p3_icc = fixtures::display_p3_icc();
    let cc = fixtures::colorchecker_srgb();
    let p3 = fixtures::wide_gamut_p3();
    let r2020 = fixtures::wide_gamut_rec2020();
    let pq = fixtures::pq_ramp();
    let hlg = fixtures::hlg_ramp();
    let exr = fixtures::exr_scene();
    vec![
        FixtureFile { file: "colorchecker.png (16-bit + cICP 1/13)".into(), bytes: fixtures::png16_cicp(&cc, [1, 13, 0, 1]), chart: cc.clone(), decode: decode::decode_png, hdr: false },
        FixtureFile { file: "colorchecker.jxl (16-bit lossless)".into(), bytes: fixtures::jxl16(&cc), chart: cc.clone(), decode: decode::decode_jxl, hdr: false },
        FixtureFile { file: "display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix)".into(), bytes: fixtures::tiff16_icc(&p3, p3_icc.clone()), chart: p3.clone(), decode: decode::decode_tiff, hdr: false },
        FixtureFile { file: "display-p3.tif (16-bit + P3 ICC, plain moxcms)".into(), bytes: fixtures::tiff16_icc(&p3, p3_icc), chart: p3.clone(), decode: decode::decode_tiff_full_moxcms, hdr: false },
        FixtureFile { file: "display-p3.png (16-bit + cICP 12/13)".into(), bytes: fixtures::png16_cicp(&p3, [12, 13, 0, 1]), chart: p3, decode: decode::decode_png, hdr: false },
        FixtureFile { file: "rec2020.png (16-bit + cICP 9/13)".into(), bytes: fixtures::png16_cicp(&r2020, [9, 13, 0, 1]), chart: r2020, decode: decode::decode_png, hdr: false },
        FixtureFile { file: "pq-ramp.png (16-bit + cICP 9/16)".into(), bytes: fixtures::png16_cicp(&pq, [9, 16, 0, 1]), chart: pq.clone(), decode: decode::decode_png, hdr: true },
        FixtureFile { file: "pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0)".into(), bytes: fixtures::avif10(&pq, 16, true, 0), chart: pq.clone(), decode: decode::decode_avif, hdr: true },
        FixtureFile { file: "pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40)".into(), bytes: fixtures::avif10(&pq, 16, false, 40), chart: pq.clone(), decode: decode::decode_avif, hdr: true },
        FixtureFile { file: "hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40)".into(), bytes: fixtures::avif10(&hlg, 18, false, 40), chart: hlg.clone(), decode: decode::decode_avif, hdr: true },
        FixtureFile { file: "hlg-ramp.png (16-bit + cICP 9/18)".into(), bytes: fixtures::png16_cicp(&hlg, [9, 18, 0, 1]), chart: hlg, decode: decode::decode_png, hdr: true },
        FixtureFile { file: "scene.exr (f32 linear Rec.709)".into(), bytes: fixtures::exr(&exr), chart: exr, decode: decode::decode_exr, hdr: true },
    ]
}

// ---------------------------------------------------------------------------------------------
// Banding

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BandingResult {
    pub ramp: &'static str,
    pub storage: &'static str,
    pub output: &'static str,
    pub distinct_levels: usize,
    /// Largest step at the edge of a plateau (≥ 2 px of identical output) — a visible band edge.
    pub max_step_delta_e2000: f64,
    pub max_step_relative_luminance: f64,
    /// Largest step divided by one 12-bit PQ code at that luminance (> 1 ≈ visible, Barten).
    pub max_step_over_pq12_jnd: f64,
    pub max_error_vs_ideal_delta_e2000: f64,
}

fn pq12_step(nits: f64) -> f64 {
    let e = color::pq_inverse_eotf(nits.max(1e-4));
    (color::pq_eotf_nits(e + 1.0 / 4095.0) - nits.max(1e-4)) / nits.max(1e-4)
}

fn banding_stats(ramp: &'static str, storage: &'static str, output: &'static str, ideal: &[f64], shown: &[f64]) -> BandingResult {
    // Achromatic: values are relative luminance (1.0 = 203 nits).
    let l = |y: f64| color::xyz_to_lab([0.9505 * y, y, 1.089 * y]);
    let mut levels = 1;
    let mut run = 1usize;
    let (mut max_de, mut max_rel, mut max_jnd, mut max_err) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for i in 1..shown.len() {
        let (a, b) = (shown[i - 1], shown[i]);
        max_err = max_err.max(color::delta_e2000(l(ideal[i]), l(b)));
        if (b - a).abs() <= 1e-12 {
            run += 1;
        } else {
            levels += 1;
            // Only edges after a plateau are quantisation bands; single-pixel steps are the ramp.
            let plateau = run >= 2;
            run = 1;
            if !plateau {
                continue;
            }
            max_de = max_de.max(color::delta_e2000(l(a), l(b)));
            let lo = a.min(b).max(1e-6);
            let rel = (b - a).abs() / lo;
            max_rel = max_rel.max(rel);
            let nits = lo * REFERENCE_WHITE_NITS;
            if nits >= 0.1 {
                max_jnd = max_jnd.max(rel / pq12_step(nits));
            }
        }
    }
    BandingResult {
        ramp,
        storage,
        output,
        distinct_levels: levels,
        max_step_delta_e2000: max_de,
        max_step_relative_luminance: max_rel,
        max_step_over_pq12_jnd: max_jnd,
        max_error_vs_ideal_delta_e2000: max_err,
    }
}

/// 8-bit vs f16 storage for an SDR shadow ramp and an HDR ramp, each displayed on 8/10-bit/f16.
#[must_use]
pub fn banding(gpu: &Gpu) -> Vec<BandingResult> {
    let mut out = Vec::new();
    let width = 16384u32;
    // SDR shadows: linear 0 → 0.1 (0 → 20 cd/m²).
    let ideal: Vec<f64> = fixtures::ramp(width, 0.1);
    let as_8bit: Vec<f64> = ideal.iter().map(|v| color::srgb_eotf((color::srgb_oetf(*v) * 255.0).round() / 255.0)).collect();
    let as_f16: Vec<f64> = ideal.iter().map(|v| f16::from_f64(*v).to_f64()).collect();
    let sdr = OutputTransform::Sdr { primaries: Primaries::Srgb, tone_map: None };
    for (storage, stored) in [("rgba8-srgb", &as_8bit), ("rgba16f-linear", &as_f16)] {
        for (output, transform, target) in [
            ("sdr 8-bit", sdr, Target::Rgba8Unorm),
            ("sdr 10-bit", sdr, Target::Rgb10a2Unorm),
            ("extended linear f16", OutputTransform::ExtendedLinearP3 { tone_map: None }, Target::Rgba16Float),
        ] {
            let shown = render_ramp(gpu, stored, transform, target);
            out.push(banding_stats("sdr shadows 0-20 nits", storage, output, &ideal, &shown));
        }
    }
    // HDR: PQ-uniform ramp 1 → 1000 cd/m².
    let (lo, hi) = (color::pq_inverse_eotf(1.0), color::pq_inverse_eotf(1000.0));
    let ideal: Vec<f64> = (0..width)
        .map(|x| color::pq_eotf_nits(lo + (hi - lo) * f64::from(x) / f64::from(width - 1)) / REFERENCE_WHITE_NITS)
        .collect();
    let pq8: Vec<f64> = ideal
        .iter()
        .map(|v| color::pq_eotf_nits((color::pq_inverse_eotf(v * REFERENCE_WHITE_NITS) * 255.0).round() / 255.0) / REFERENCE_WHITE_NITS)
        .collect();
    let today: Vec<f64> = ideal
        .iter()
        .map(|v| {
            // Today's path: HDR flattened to 8-bit sRGB (clip at SDR white).
            color::srgb_eotf((color::srgb_oetf(v.min(1.0)) * 255.0).round() / 255.0)
        })
        .collect();
    let as_f16: Vec<f64> = ideal.iter().map(|v| f16::from_f64(*v).to_f64()).collect();
    for (storage, stored) in [("today: rgba8-srgb (clipped)", &today), ("8-bit PQ", &pq8), ("rgba16f-linear", &as_f16)] {
        for (output, transform, target) in [
            ("pq 10-bit", OutputTransform::Pq, Target::Rgb10a2Unorm),
            ("pq f16", OutputTransform::Pq, Target::Rgba16Float),
        ] {
            let shown = render_ramp(gpu, stored, transform, target);
            out.push(banding_stats("hdr pq 1-1000 nits", storage, output, &ideal, &shown));
        }
    }
    out
}

fn render_ramp(gpu: &Gpu, values: &[f64], transform: OutputTransform, target: Target) -> Vec<f64> {
    let width = values.len() as u32;
    let pixels: Vec<f16> = values.iter().flat_map(|v| [*v, *v, *v, 1.0].map(f16::from_f64)).collect();
    let readback = gpu.render(width, 1, &pixels, transform, target);
    readback.iter().map(|p| transform.decode_to_xyz([p[0], p[1], p[2]])[1]).collect()
}

// ---------------------------------------------------------------------------------------------
// Gain maps

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GainMapCase {
    pub file: String,
    pub writer: &'static str,
    pub display_headroom_log2: f64,
    pub weight: f64,
    pub max_delta_e2000: f64,
    pub max_relative_luminance_error: f64,
    pub patches: Vec<PatchResult>,
}

/// Evaluates our own Ultra HDR JPEG writer → reader → apply → GPU scRGB.
#[must_use]
pub fn gain_map_cases(gpu: &Gpu) -> Vec<GainMapCase> {
    let patches = fixtures::gain_map_patches();
    let metadata = fixtures::gain_map_metadata(&patches);
    let to2020 = color::conversion(Primaries::Srgb, Primaries::Rec2020);
    let mut out = Vec::new();
    for quality in [90u8, 100] {
        let bytes = fixtures::ultra_hdr_jpeg(&patches, quality);
        for headroom in [0.0, 1.0, 2.0, 3.0] {
            let Ok(decoded) = decode::decode_gain_map_jpeg(&bytes, Some(headroom)) else { continue };
            let weight = metadata.weight(headroom);
            let rows: Vec<(String, Rgb, (u32, u32))> = patches
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let truth = color::mul_vec(&to2020, fixtures::gain_map_truth(p, weight));
                    let i = i as u32;
                    (p.name.clone(), truth, ((i % fixtures::COLUMNS) * fixtures::PATCH + 8, (i / fixtures::COLUMNS) * fixtures::PATCH + 8))
                })
                .collect();
            let case = evaluate(gpu, "ultra-hdr.jpg", "gain-map", &rows, &decoded, OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float);
            out.push(GainMapCase {
                file: format!("ultra-hdr q{quality}.jpg ({} bytes)", bytes.len()),
                writer: "spike (ISO 21496-1 APP2 + hdrgm XMP)",
                display_headroom_log2: headroom,
                weight,
                max_delta_e2000: case.max_delta_e2000,
                max_relative_luminance_error: case.max_relative_luminance_error,
                patches: case.patches,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// macOS ImageIO / CoreImage as independent writer and reader.

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleResults {
    pub notes: Vec<String>,
    pub imageio_summaries: Vec<serde_json::Value>,
    pub cases: Vec<CaseResult>,
    pub gain_maps: Vec<GainMapCase>,
}

fn gain_map_rows(weight_one: bool) -> Vec<(String, Rgb, (u32, u32))> {
    let to2020 = color::conversion(Primaries::Srgb, Primaries::Rec2020);
    fixtures::gain_map_patches()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let truth = color::mul_vec(&to2020, if weight_one { p.hdr } else { p.sdr });
            let i = i as u32;
            (p.name.clone(), truth, ((i % fixtures::COLUMNS) * fixtures::PATCH + 8, (i / fixtures::COLUMNS) * fixtures::PATCH + 8))
        })
        .collect()
}

#[must_use]
pub fn apple_cases(gpu: &Gpu, helper: &crate::apple::Helper) -> AppleResults {
    let mut r = AppleResults::default();
    let pq = fixtures::pq_ramp();
    let patches = chart_patches(&pq);
    match helper.encode_pq(&pq, "avif") {
        Ok(_) => r.notes.push("ImageIO wrote a PQ AVIF".into()),
        Err(e) => r.notes.push(format!("ImageIO AVIF encode of 16-bit PQ CGImage failed ({}); AVIF fixtures come from rav1e", e.trim())),
    }
    if let Ok(bytes) = helper.encode_pq(&pq, "heic") {
        if let Ok(d) = helper.decode_hdr(&bytes, "heic", "heic (ImageIO)", 1.0) {
            r.imageio_summaries.push(serde_json::json!({"file": "pq-ramp.heic (ImageIO writer)", "bytes": bytes.len(), "decode": d.summary}));
            if let Some(image) = d.image {
                for (transform, target) in [(OutputTransform::Pq, Target::Rgba16Float), (OutputTransform::Pq, Target::Rgb10a2Unorm), (OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float)] {
                    r.cases.push(evaluate(gpu, "pq-ramp.heic (ImageIO 10-bit HEVC, ImageIO decode-to-HDR)", pq.name, &patches, &image, transform, target));
                }
            }
        }
    }
    for avif in [("pq-ramp.avif (rav1e YUV q40, ImageIO decode-to-HDR)", fixtures::avif10(&pq, 16, false, 40))] {
        if let Ok(d) = helper.decode_hdr(&avif.1, "avif", "avif (ImageIO)", 1.0) {
            r.imageio_summaries.push(serde_json::json!({"file": avif.0, "decode": d.summary}));
            if let Some(image) = d.image {
                r.cases.push(evaluate(gpu, avif.0, pq.name, &patches, &image, OutputTransform::Pq, Target::Rgba16Float));
            }
        }
    }
    let scrgb = OutputTransform::ScRgb { sdr_white_nits: 203.0 };
    for ext in ["heic", "jpg"] {
        let Ok(bytes) = helper.encode_gain_map(ext) else {
            r.notes.push(format!("CoreImage gain-map {ext} encode failed"));
            continue;
        };
        let mut imageio_image = None;
        if let Ok(d) = helper.decode_hdr(&bytes, ext, "gain map (ImageIO)", 1.0) {
            r.imageio_summaries.push(serde_json::json!({"file": format!("gainmap.{ext} (CoreImage writer)"), "bytes": bytes.len(), "decode": d.summary}));
            if let Some(image) = d.image {
                imageio_image = Some(image.clone());
                let case = evaluate(gpu, "gainmap (ImageIO decode-to-HDR)", "gain-map", &gain_map_rows(true), &image, scrgb, Target::Rgba16Float);
                r.gain_maps.push(GainMapCase {
                    file: format!("gainmap.{ext} ({} bytes)", bytes.len()),
                    writer: "CoreImage (macOS) → ImageIO kCGImageSourceDecodeToHDR",
                    display_headroom_log2: f64::NAN,
                    weight: 1.0,
                    max_delta_e2000: case.max_delta_e2000,
                    max_relative_luminance_error: case.max_relative_luminance_error,
                    patches: case.patches,
                });
            }
        }
        if ext == "jpg" {
            for (headroom, full) in [(0.0, false), (16.0, true)] {
                match decode::decode_gain_map_jpeg(&bytes, Some(headroom)) {
                    Ok(image) => {
                        let weight = image.gain_map.as_ref().map_or(0.0, |g| g.metadata.weight(headroom));
                        let case = evaluate(gpu, "gainmap.jpg", "gain-map", &gain_map_rows(full), &image, scrgb, Target::Rgba16Float);
                        r.gain_maps.push(GainMapCase {
                            file: format!("gainmap.jpg ({} bytes)", bytes.len()),
                            writer: "CoreImage (macOS) → spike ISO 21496-1 reader",
                            display_headroom_log2: headroom,
                            weight,
                            max_delta_e2000: case.max_delta_e2000,
                            max_relative_luminance_error: case.max_relative_luminance_error,
                            patches: case.patches,
                        });
                        if let (true, Some(reference)) = (full, imageio_image.as_ref()) {
                            // Same file, two readers: truth = ImageIO's decoded pixel.
                            let rows: Vec<(String, Rgb, (u32, u32))> = gain_map_rows(true)
                                .into_iter()
                                .map(|(name, _, (x, y))| {
                                    let p = reference.pixel(x, y);
                                    (name, [p[0], p[1], p[2]], (x, y))
                                })
                                .collect();
                            let case = evaluate(gpu, "gainmap.jpg", "gain-map", &rows, &image, scrgb, Target::Rgba16Float);
                            r.gain_maps.push(GainMapCase {
                                file: format!("gainmap.jpg ({} bytes)", bytes.len()),
                                writer: "spike reader vs ImageIO reader (same CoreImage file)",
                                display_headroom_log2: headroom,
                                weight,
                                max_delta_e2000: case.max_delta_e2000,
                                max_relative_luminance_error: case.max_relative_luminance_error,
                                patches: case.patches,
                            });
                        }
                        if full {
                            r.imageio_summaries.push(serde_json::json!({"file": "gainmap.jpg metadata (spike reader)", "metadata": image.gain_map.as_ref().map(|g| &g.metadata)}));
                        }
                    }
                    Err(e) => r.notes.push(format!("spike reader failed on CoreImage JPEG: {e}")),
                }
            }
        }
    }
    r
}
