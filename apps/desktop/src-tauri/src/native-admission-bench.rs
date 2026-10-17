use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

fn statistics(name: &str, samples: &[f64], duration: f64) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":duration,
        "p50Ms":percentile(50),"p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":sorted.last(),"samplesMs":samples})
}

#[test]
#[ignore = "optimized admission/drain component measurement; explicit output and machine required"]
fn optimized_native_departure_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_DEPARTURE_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let gate = Arc::new(NativeAdmission::default());
    let mut scenarios = Vec::new();
    let mut samples = Vec::new();
    let started = Instant::now();
    for _ in 0..512 {
        let tick = Instant::now();
        drop(gate.activity()?);
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    scenarios.push(statistics(
        "activity-admit-and-release",
        &samples,
        started.elapsed().as_secs_f64() * 1000.0,
    ));
    for count in [0, 8, 64] {
        let mut samples = Vec::new();
        let started = Instant::now();
        for _ in 0..512 {
            let activities = (0..count)
                .map(|_| gate.activity())
                .collect::<Result<Vec<_>, _>>()?;
            let tick = Instant::now();
            let departure = gate.depart()?;
            drop(activities);
            drop(runtime.block_on(departure.drain(Duration::from_secs(1)))?);
            drop(departure);
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        scenarios.push(statistics(
            &format!("departure-release-{count}-leases-and-drain"),
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
        ));
    }
    for count in [0, 8, 64] {
        let state = crate::native_close_state::NativeCloseState::default();
        let document = Arc::new(NativeAdmission::default());
        let mut samples = Vec::new();
        let started = Instant::now();
        for _ in 0..512 {
            let activities = (0..count)
                .map(|_| Ok((gate.activity()?, document.activity()?)))
                .collect::<Result<Vec<_>, String>>()?;
            let tick = Instant::now();
            let work = state
                .request(crate::native_close_state::CloseTarget::Window, &gate, &document)?
                .ok_or("missing close producer")?;
            state.request(
                crate::native_close_state::CloseTarget::Application,
                &gate,
                &document,
            )?;
            state.decide(work.id, true)?;
            state.draining(work.id)?;
            drop(activities);
            drop(runtime.block_on(work.application.drain(Duration::from_secs(1)))?);
            drop(runtime.block_on(work.document.drain(Duration::from_secs(1)))?);
            state.prepared(work.id)?;
            state.closing(work.id)?;
            state.recovering(work.id)?;
            state.recovered(work, None)?;
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        scenarios.push(statistics(
            &format!("close-coalesce-drain-recover-{count}-paired-leases"),
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
        ));
    }
    let files = [
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/native-admission-bench.rs",
        "apps/desktop/src-tauri/src/native-close-state.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for file in files {
        fingerprint.update(file.as_bytes());
        fingerprint.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() || !dirty.status.success() {
        return Err("missing source provenance".into());
    }
    let report = serde_json::json!({"benchmark":"native-document-admission", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(), "gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),
        "scenarios":scenarios,"hostWorkloadsControlled":false,"existingBudgetChanged":false,
        "scope":"Admission, synchronous lease release, ready drain, close coalescing and terminal/recovery transitions only. Excludes producer work, cache throughput, SQLite, GPU, IPC, event delivery, worker termination and complete window closure. The close component has no previous implementation baseline; existing admission scenarios remain comparable."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
