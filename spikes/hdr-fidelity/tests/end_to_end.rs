//! Go/no-go thresholds from the phase 0 brief, asserted end to end on the GPU (headless).
//! Requires a wgpu adapter; on a machine without one these tests fail rather than skip.

use hdr_fidelity_spike::color::Primaries;
use hdr_fidelity_spike::fidelity::{self, CaseResult};
use hdr_fidelity_spike::gpu::{Gpu, Target};
use hdr_fidelity_spike::transform::OutputTransform;
use hdr_fidelity_spike::{decode, fixtures};

fn gpu() -> Gpu {
    Gpu::new().expect("a wgpu adapter is required for the end-to-end fidelity tests")
}

fn run(gpu: &Gpu, file: &str, chart: &fixtures::Chart, bytes: &[u8], decode: fn(&[u8]) -> decode::DecodeResult, transform: OutputTransform, target: Target) -> CaseResult {
    let decoded = decode(bytes).expect("fixture decodes");
    fidelity::evaluate(gpu, file, chart.name, &fidelity::chart_patches(chart), &decoded, transform, target)
}

#[test]
fn sdr_colorchecker_is_below_one_delta_e_on_every_output() {
    let gpu = gpu();
    let chart = fixtures::colorchecker_srgb();
    let png = fixtures::png16_cicp(&chart, [1, 13, 0, 1]);
    for (transform, target) in fidelity::sdr_targets() {
        let case = run(&gpu, "colorchecker.png", &chart, &png, decode::decode_png, transform, target);
        assert!(case.max_delta_e2000 < 1.0, "{} {}: ΔE {}", case.transform_name, case.target, case.max_delta_e2000);
    }
}

#[test]
fn display_p3_icc_and_cicp_are_below_one_delta_e() {
    let gpu = gpu();
    let chart = fixtures::wide_gamut_p3();
    let tiff = fixtures::tiff16_icc(&chart, fixtures::display_p3_icc());
    let png = fixtures::png16_cicp(&chart, [12, 13, 0, 1]);
    for (bytes, decode) in [(&tiff, decode::decode_tiff as fn(&[u8]) -> _), (&png, decode::decode_png)] {
        for (transform, target) in [
            (OutputTransform::Sdr { primaries: Primaries::DisplayP3, tone_map: None }, Target::Rgb10a2Unorm),
            (OutputTransform::ExtendedLinearP3 { tone_map: None }, Target::Rgba16Float),
            (OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float),
        ] {
            let case = run(&gpu, "p3", &chart, bytes, decode, transform, target);
            assert!(case.max_delta_e2000 < 1.0, "{} {}: ΔE {}", case.transform_name, case.target, case.max_delta_e2000);
            assert!(case.max_decode_delta_e2000 < 0.1, "decode ΔE {}", case.max_decode_delta_e2000);
        }
    }
}

#[test]
fn plain_moxcms_clamps_display_p3_red_regression() {
    // Regression guard for the finding: moxcms' ICC → linear Rec.2020 clamps P3 red (0.0012
    // outside Rec.2020); the TRC + PCS matrix path must stay unclamped.
    let chart = fixtures::wide_gamut_p3();
    let tiff = fixtures::tiff16_icc(&chart, fixtures::display_p3_icc());
    let (x, y) = chart.centre(0);
    let clamped = decode::decode_tiff_full_moxcms(&tiff).expect("decodes").pixel(x, y);
    let exact = decode::decode_tiff(&tiff).expect("decodes").pixel(x, y);
    assert!(clamped[2] >= 0.0);
    assert!(exact[2] < -0.0005, "blue {}", exact[2]);
}

#[test]
fn pq_luminance_error_is_within_one_percent_from_1_to_1000_nits() {
    let gpu = gpu();
    let chart = fixtures::pq_ramp();
    let png = fixtures::png16_cicp(&chart, [9, 16, 0, 1]);
    // Near-lossless 10-bit GBR AVIF: isolates decoder + pipeline precision from AV1 compression
    // loss (a lossy q40 file is off by up to 4.8 % at 20 nits in *both* this decoder and ImageIO).
    let avif = fixtures::avif10(&chart, 16, true, 0);
    for (bytes, decode) in [(&png, decode::decode_png as fn(&[u8]) -> _), (&avif, decode::decode_avif)] {
        for (transform, target) in [
            (OutputTransform::Pq, Target::Rgb10a2Unorm),
            (OutputTransform::Pq, Target::Rgba16Float),
            (OutputTransform::ScRgb { sdr_white_nits: 203.0 }, Target::Rgba16Float),
        ] {
            let case = run(&gpu, "pq", &chart, bytes, decode, transform, target);
            let ramp_max = case.patches.iter().filter(|p| p.name.ends_with("nits")).map(|p| p.relative_luminance_error).fold(0.0, f64::max);
            assert!(ramp_max <= 0.01, "{} {}: {:.3} %", case.transform_name, case.target, ramp_max * 100.0);
        }
    }
}

#[test]
fn f16_storage_removes_hdr_banding_that_8_bit_pq_shows() {
    let gpu = gpu();
    let results = fidelity::banding(&gpu);
    let find = |storage: &str, output: &str| {
        results.iter().find(|b| b.ramp.starts_with("hdr") && b.storage == storage && b.output == output).expect("banding row")
    };
    assert!(find("rgba16f-linear", "pq f16").max_step_over_pq12_jnd <= 2.5);
    assert!(find("8-bit PQ", "pq f16").max_step_over_pq12_jnd > 10.0);
}

#[test]
fn spike_gain_map_jpeg_recovers_the_alternate_at_full_headroom() {
    let gpu = gpu();
    let cases = fidelity::gain_map_cases(&gpu);
    assert!(!cases.is_empty());
    for case in cases.iter().filter(|c| c.file.contains("q100")) {
        assert!(case.max_delta_e2000 < 1.0, "headroom {} ΔE {}", case.display_headroom_log2, case.max_delta_e2000);
    }
    let full = cases.iter().find(|c| c.weight == 1.0).expect("full weight case");
    let specular = full.patches.iter().find(|p| p.name == "specular x4").expect("patch");
    assert!((specular.got_nits - 812.0).abs() / 812.0 < 0.01, "{}", specular.got_nits);
}
