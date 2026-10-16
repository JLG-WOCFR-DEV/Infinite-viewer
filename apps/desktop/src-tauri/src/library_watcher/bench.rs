//! Measures the real native watcher backend and coordinator ownership boundary.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::LibraryWatchState;

fn scenario(width: usize) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let folders = tempfile::tempdir()?;
    let roots = (0..width)
        .map(|index| {
            let path = folders.path().join(index.to_string());
            std::fs::create_dir(&path)?;
            Ok::<_, std::io::Error>((Uuid::new_v4(), path))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let state = LibraryWatchState::default();
    let mut samples = Vec::new();
    let started = Instant::now();
    for index in 0..200 {
        let measured = Instant::now();
        let receivers = roots
            .iter()
            .map(|(root, path)| state.start_watch(*root, path))
            .collect::<Result<Vec<_>, _>>()?;
        state.stop_all_for_benchmark()?;
        drop(receivers);
        if index >= 2 {
            samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
        }
        if samples.len() >= 16 && started.elapsed() >= Duration::from_secs(2) {
            break;
        }
    }
    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
    samples.sort_by(f64::total_cmp);
    let percentile = |n: usize| samples[(samples.len() * n).div_ceil(100).saturating_sub(1)];
    Ok(json!({
        "name": format!("native-watch-start-stop-{width}"), "requestCountPerSample": width,
        "sampleCount": samples.len(), "warmupCount": 2, "durationMs": duration_ms,
        "p50Ms": percentile(50), "p95Ms": percentile(95), "p99Ms": percentile(99),
        "maxMs": samples.last().copied().ok_or("empty samples")?,
        "scope": "subscribe empty native directories, retain coordinator receivers and stop all watchers; no scan, IPC or GPU",
    }))
}

#[test]
#[ignore = "optimized local evidence; explicit phase/output/machine environment required"]
fn optimized_native_watch_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let phase = std::env::var("INFINITE_VIEWER_WATCH_BENCH_PHASE")?;
    if !matches!(phase.as_str(), "baseline" | "after") {
        return Err("invalid phase".into());
    }
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity is required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_WATCH_BENCH_OUTPUT")?);
    if !output.starts_with(root.join("artifacts")) {
        return Err("output must belong to artifacts".into());
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let mut fingerprint = Sha256::new();
    for file in [
        "apps/desktop/src-tauri/src/library_watcher.rs",
        "apps/desktop/src-tauri/src/library_commands.rs",
        "crates/library-scanner/src/watch_lifecycle.rs",
    ] {
        fingerprint.update(file.as_bytes());
        match std::fs::read(root.join(file)) {
            Ok(bytes) => fingerprint.update(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => fingerprint.update(b"absent"),
            Err(error) => return Err(error.into()),
        }
    }
    let report = json!({
        "schemaVersion": 1, "benchmark": "native-source-watch-ownership", "phase": phase,
        "releaseBuild": true, "gitSha": String::from_utf8(git.stdout)?.trim(), "gitDirty": true,
        "sourceFingerprint": format!("{:x}", fingerprint.finalize()),
        "machine": machine, "architecture": std::env::consts::ARCH,
        "generatedAtUnixMs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "hostWorkloadsControlled": false, "scenarios": [scenario(1)?, scenario(24)?],
        "qualification": "observational native watcher ownership cost; the baseline retains one watcher and the after implementation retains all requested roots; no release or UI frame qualification",
    });
    std::fs::create_dir_all(output.parent().ok_or("output parent missing")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
