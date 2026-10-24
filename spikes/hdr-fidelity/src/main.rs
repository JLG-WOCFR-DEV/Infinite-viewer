//! `hdr-fidelity-spike <fidelity|bench|fixtures> <out-dir>`

use std::path::PathBuf;

use hdr_fidelity_spike::{fidelity, gpu::Gpu};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "fidelity".into());
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/evidence".into()));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    match command.as_str() {
        "fidelity" => run_fidelity(&out),
        other => Err(format!("unknown command {other}")),
    }
}

fn run_fidelity(out: &std::path::Path) -> Result<(), String> {
    let gpu = Gpu::new()?;
    eprintln!("adapter: {}", gpu.adapter);
    let mut cases = Vec::new();
    for fixture in fidelity::fixture_files() {
        let decoded = match (fixture.decode)(&fixture.bytes) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: decode failed: {e}", fixture.file);
                continue;
            }
        };
        let targets = if fixture.hdr { fidelity::hdr_targets() } else { fidelity::sdr_targets() };
        let patches = fidelity::chart_patches(&fixture.chart);
        for (transform, target) in targets {
            let case = fidelity::evaluate(&gpu, &fixture.file, fixture.chart.name, &patches, &decoded, transform, target);
            eprintln!(
                "{:<46} {:<40} {:<13} in-gamut {:>2}/{:<2} ΔE max {:>6.3} mean {:>6.3} | lum max {:>7.4}% | decode ΔE {:>6.4} | gpu-cpu {:>8.5}",
                case.file, case.transform_name, case.target, case.in_gamut_patches, case.patches.len(), case.max_delta_e2000,
                case.mean_delta_e2000, case.max_relative_luminance_error * 100.0, case.max_decode_delta_e2000, case.max_gpu_vs_cpu
            );
            cases.push(case);
        }
    }
    let banding = fidelity::banding(&gpu);
    for b in &banding {
        eprintln!(
            "banding {:<24} {:<28} {:<20} levels {:>5} step ΔE {:>6.3} step {:>7.3}% /JND12 {:>6.2} err ΔE {:>6.3}",
            b.ramp, b.storage, b.output, b.distinct_levels, b.max_step_delta_e2000, b.max_step_relative_luminance * 100.0, b.max_step_over_pq12_jnd, b.max_error_vs_ideal_delta_e2000
        );
    }
    let gain_maps = fidelity::gain_map_cases(&gpu);
    for g in &gain_maps {
        eprintln!(
            "gainmap {:<32} headroom {:.1} w {:.2} ΔE max {:>6.3} lum max {:>7.3}%",
            g.file, g.display_headroom_log2, g.weight, g.max_delta_e2000, g.max_relative_luminance_error * 100.0
        );
    }
    let apple = match hdr_fidelity_spike::apple::Helper::build("scripts/apple_imageio.swift".as_ref(), "target/apple".as_ref()) {
        Ok(helper) => fidelity::apple_cases(&gpu, &helper),
        Err(e) => fidelity::AppleResults { notes: vec![format!("Apple helper unavailable: {e}")], ..Default::default() },
    };
    for n in &apple.notes {
        eprintln!("apple: {n}");
    }
    for c in &apple.cases {
        eprintln!("apple {:<60} {:<14} {:<13} ΔE max {:>6.3} | lum max {:>7.4}%", c.file, c.transform_name, c.target, c.max_delta_e2000, c.max_relative_luminance_error * 100.0);
    }
    for g in &apple.gain_maps {
        eprintln!("apple gainmap {:<28} {:<52} headroom {:>4} w {:.2} ΔE max {:>6.3} lum max {:>7.3}%", g.file, g.writer, g.display_headroom_log2, g.weight, g.max_delta_e2000, g.max_relative_luminance_error * 100.0);
    }
    let report = serde_json::json!({
        "adapter": gpu.adapter,
        "cases": cases,
        "banding": banding,
        "gainMaps": gain_maps,
        "apple": apple,
    });
    let path = out.join("fidelity.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    eprintln!("wrote {}", path.display());
    Ok(())
}
