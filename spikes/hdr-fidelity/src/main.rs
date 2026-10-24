//! `hdr-fidelity-spike <fidelity|bench|fixtures> <out-dir>`

use std::path::PathBuf;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::Ordering;

use hdr_fidelity_spike::{bench, fidelity, gpu::Gpu};

/// Counts live heap bytes so the bench can report peak memory per sample.
struct Counting;

// SAFETY: forwards to the system allocator; only adds relaxed atomic bookkeeping.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = bench::CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            bench::PEAK.fetch_max(now, Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) };
        bench::CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            if new_size >= layout.size() {
                let now = bench::CURRENT.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size - layout.size();
                bench::PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                bench::CURRENT.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        out
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "fidelity".into());
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/evidence".into()));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    match command.as_str() {
        "fidelity" => run_fidelity(&out),
        "bench" => run_bench(&out, false),
        "bench-quick" => run_bench(&out, true),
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

fn command(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// e.g. `macos-27.0.1-arm64-apple-m4-24gb` (no host name, no user paths).
fn machine() -> String {
    let os = command("sw_vers", &["-productVersion"]);
    let cpu = command("sysctl", &["-n", "machdep.cpu.brand_string"]).to_lowercase().replace(' ', "-");
    let mem: u64 = command("sysctl", &["-n", "hw.memsize"]).parse().unwrap_or(0);
    format!("macos-{os}-{}-{cpu}-{}gb", std::env::consts::ARCH.replace("aarch64", "arm64"), mem >> 30)
}

fn run_bench(out: &std::path::Path, quick: bool) -> Result<(), String> {
    let gpu = Gpu::new().ok();
    let load_start = command("sysctl", &["-n", "vm.loadavg"]);
    let started = std::time::Instant::now();
    let (scenarios, notes) = bench::run(gpu.as_ref(), quick);
    let load_end = command("sysctl", &["-n", "vm.loadavg"]);
    let cores: f64 = command("sysctl", &["-n", "hw.ncpu"]).parse().unwrap_or(1.0);
    let load1 = |s: &str| s.trim_matches(|c| c == '{' || c == '}').split_whitespace().next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let contended = load1(&load_start).max(load1(&load_end)) > cores * 0.5;
    for n in &notes {
        eprintln!("note: {n}");
    }
    let dirty = !command("git", &["status", "--porcelain", "--", "."]).is_empty();
    let report = serde_json::json!({
        "schemaVersion": 1,
        "reportKind": "aggregate",
        "benchmark": "phase0-hdr-fidelity-costs",
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "releaseBuild": !cfg!(debug_assertions),
        "machine": machine(),
        "adapter": gpu.as_ref().map(|g| g.adapter.clone()),
        "gitSha": command("git", &["rev-parse", "HEAD"]),
        "gitDirty": dirty,
        "rust": command("rustc", &["--version"]),
        "generatedAtUnixMs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()),
        "totalDurationMs": started.elapsed().as_secs_f64() * 1e3,
        "loadAverageStart": load_start,
        "loadAverageEnd": load_end,
        "logicalCores": cores,
        "contended": contended,
        "evidenceValid": !contended,
        "evidenceNote": "Timings are upper bounds when contended: other local sessions were compiling during the run.",
        "quantileMethod": "nearest-rank; with n < 100 samples p99 equals max",
        "content": "synthetic photo-like scene (fBm + HDR highlights + 0.6 % per-pixel noise), no personal images",
        "scenarios": scenarios,
        "notes": notes,
    });
    let path = out.join(if quick { "costs-quick.json" } else { "costs.json" });
    std::fs::write(&path, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    eprintln!("wrote {}", path.display());
    Ok(())
}
