use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "optimized semantic publication benchmark; explicit provenance required"]
fn optimized_camera_publication_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_PUBLICATION_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let (id, receipt) = tests::receipt()?;
    let mut scenarios = Vec::new();
    for count in [0, 3_003, 100_000] {
        let state = BoardPublicationState::default();
        let mut samples = Vec::new();
        let mut bytes = 0;
        let started = Instant::now();
        for _ in 0..512 {
            let tick = Instant::now();
            let notice = CameraPublication::new(id, 0, receipt, Some((count, Some(id))))?;
            let publish = state.record(notice)?.ok_or("publication unexpectedly retired")?;
            let payload = serde_json::to_vec(&publish)?;
            bytes = payload.len();
            std::hint::black_box(&payload);
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        let mut sorted = samples.clone();
        sorted.sort_by(f64::total_cmp);
        let p = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"selectedCount":count,"serializedBytes":bytes,"sampleCount":samples.len(),"durationMs":duration,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":sorted.last(),"samplesMs":samples}));
    }
    let files = [
        "apps/desktop/src-tauri/src/board-publication.rs",
        "apps/desktop/src-tauri/src/board-publication-bench.rs",
        "apps/desktop/src-tauri/src/board-publication-tests.rs",
        "apps/desktop/src-tauri/src/viewport-board.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for name in files {
        fingerprint.update(name.as_bytes());
        fingerprint.update(std::fs::read(root.join(name))?);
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
        return Err("git provenance unavailable".into());
    }
    let report = serde_json::json!({"benchmark":"native-camera-publication","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,"sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"scenarios":scenarios,"existingBudgetChanged":false,"hostWorkloadsControlled":false,"scope":"Receipt validation, one cached metadata notice and JSON encoding. No SQLite write, Tauri event delivery, chrome processing or GPU/frame qualification. No geometry or per-frame publications."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
