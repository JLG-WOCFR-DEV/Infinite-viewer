//! Optimized local evidence for the actual detached rename mutation executor.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::run_rename_mutation;
use crate::library_watcher::LibraryWatchState;

#[test]
#[ignore = "optimized local evidence; requires explicit phase, output and machine environment"]
fn optimized_rename_mutation_permit_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let phase = std::env::var("INFINITE_VIEWER_RENAME_BENCH_PHASE")?;
    if !matches!(phase.as_str(), "baseline" | "after") {
        return Err("invalid benchmark phase".into());
    }
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity is required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_RENAME_BENCH_OUTPUT")?);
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
    let mut fingerprint = Sha256::new();
    for relative in [
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/native-work.rs",
        "apps/desktop/src-tauri/src/rename_commands.rs",
        "apps/desktop/src-tauri/src/library_watcher.rs",
        "apps/desktop/src-tauri/src/rename_commands/mutation_permit_bench.rs",
    ] {
        fingerprint.update(relative.as_bytes());
        fingerprint.update(std::fs::read(root.join(relative))?);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let mutations = Arc::new(Mutex::new(()));
    let admission = Arc::new(crate::native_admission::NativeAdmission::default());
    let watches = LibraryWatchState::default();
    let mut samples = Vec::with_capacity(100_000);
    let started = Instant::now();
    for index in 0..1_000_000 {
        let measured = Instant::now();
        runtime
            .block_on(run_rename_mutation(
                Arc::clone(&admission),
                Arc::clone(&mutations),
                watches.shared_scan_gate(),
                || {
                    std::hint::black_box(());
                    Ok(())
                },
            ))
            .map_err(|error| format!("mutation executor failed: {}", error.code))?;
        if index >= 200 {
            samples.push(measured.elapsed().as_secs_f64() * 1_000_000.0);
        }
        if samples.len() >= 10_000 && started.elapsed() >= Duration::from_secs(2) {
            break;
        }
    }
    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let raw_samples = samples.clone();
    samples.sort_by(f64::total_cmp);
    let percentile = |value: usize| samples[(samples.len() * value).div_ceil(100).saturating_sub(1)];
    let report = json!({
        "schemaVersion": 1, "benchmark": "native-rename-mutation-permit", "phase": phase,
        "releaseBuild": true, "gitSha": String::from_utf8(git.stdout)?.trim(),
        "gitDirty": !std::process::Command::new("git").args(["status", "--porcelain"]).current_dir(&root).output()?.stdout.is_empty(),
        "sourceFingerprint": format!("{:x}", fingerprint.finalize()),
        "machine": machine, "architecture": std::env::consts::ARCH,
        "generatedAtUnixMs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "hostWorkloadsControlled": false,
        "scenarios": [{
            "name": "uncontended-detached-blocking-mutation", "sampleCount": samples.len(),
            "warmupCount": 200, "durationMs": duration_ms, "samplesUs": raw_samples, "p50Us": percentile(50),
            "p95Us": percentile(95), "p99Us": percentile(99),
            "maxUs": samples.last().copied().ok_or("empty benchmark")?,
            "scope": "actual rename executor application admission, permit acquisition, detached task, blocking dispatch and completion; excludes filesystem, SQL, IPC and GPU",
        }],
        "qualification": "observational uncontended synchronization cost; does not qualify publication throughput, a UI frame or a release",
    });
    std::fs::create_dir_all(output.parent().ok_or("output parent missing")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
