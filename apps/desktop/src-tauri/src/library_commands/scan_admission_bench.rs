//! Optimized evidence for the actual native admission/cancellation boundary.

use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{ActiveScanRegistration, LibraryScanState};

fn admit(state: &LibraryScanState, scan_id: Uuid, root_id: Uuid) -> Result<ActiveScanRegistration, String> {
    state.register_source(scan_id, Some(root_id))
}

fn scenario(width: usize) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let state = LibraryScanState::default();
    let roots = (0..width).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
    let mut samples = Vec::with_capacity(100_000);
    let started = Instant::now();
    for index in 0..1_000_000 {
        let scans = (0..width).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        let measured = Instant::now();
        let registrations = scans
            .iter()
            .zip(&roots)
            .map(|(scan, root)| admit(&state, *scan, *root))
            .collect::<Result<Vec<_>, _>>()?;
        for scan in &scans {
            black_box(state.cancel(*scan)?);
        }
        drop(registrations);
        if index >= 200 {
            samples.push(measured.elapsed().as_secs_f64() * 1_000_000.0);
        }
        if samples.len() >= 10_000 && started.elapsed() >= Duration::from_secs(2) {
            break;
        }
    }
    let measured_duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
    samples.sort_by(f64::total_cmp);
    let percentile = |numerator: usize| samples[(samples.len() * numerator).div_ceil(100).saturating_sub(1)];
    Ok(json!({
        "name": format!("register-cancel-release-{width}"),
        "sampleCount": samples.len(), "warmupCount": 200,
        "durationMs": measured_duration_ms, "p50Us": percentile(50), "p95Us": percentile(95),
        "p99Us": percentile(99), "maxUs": samples.last().copied().ok_or("empty benchmark")?,
        "requestCountPerSample": width,
        "scope": "native registration, scan-ID cancellation and RAII release; excludes enumeration, I/O, IPC and GPU",
    }))
}

#[test]
#[ignore = "optimized local evidence; requires explicit phase, output and machine environment"]
fn optimized_native_scan_admission_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let phase = std::env::var("INFINITE_VIEWER_SCAN_BENCH_PHASE")?;
    if !matches!(phase.as_str(), "baseline" | "after") {
        return Err("invalid benchmark phase".into());
    }
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity is required".into());
    }
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SCAN_BENCH_OUTPUT")?);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    if !output.starts_with(root.join("artifacts")) {
        return Err("benchmark output must belong to artifacts".into());
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let files = [
        "apps/desktop/src-tauri/src/library_commands.rs",
        "apps/desktop/src-tauri/src/library_watcher.rs",
        "crates/library-scanner/src/lib.rs",
        "crates/library-scanner/src/scan_admission.rs",
    ];
    let mut fingerprint = Sha256::new();
    for relative in files {
        fingerprint.update(relative.as_bytes());
        match std::fs::read(root.join(relative)) {
            Ok(bytes) => fingerprint.update(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => fingerprint.update(b"absent"),
            Err(error) => return Err(error.into()),
        }
    }
    let report = json!({
        "schemaVersion": 1, "benchmark": "native-source-scan-admission", "phase": phase,
        "releaseBuild": true, "gitSha": String::from_utf8(git.stdout)?.trim(), "gitDirty": true,
        "sourceFingerprint": format!("{:x}", fingerprint.finalize()),
        "machine": machine, "architecture": std::env::consts::ARCH,
        "generatedAtUnixMs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "hostWorkloadsControlled": false,
        "scenarios": [scenario(1)?, scenario(24)?],
        "qualification": "observational admission/cancellation cost; does not qualify scan throughput, a UI frame or a release",
    });
    std::fs::create_dir_all(output.parent().ok_or("output parent missing")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
