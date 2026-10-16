//! Optimized control-cost evidence; native folder probes remain outside the sample.
use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{FolderGrants, probe_folder_identity};

fn scenario(width: usize) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().canonicalize()?;
    let evidence = probe_folder_identity(&path);
    let roots = (0..width).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
    let mut grants = FolderGrants::default();
    let mut samples = Vec::new();
    let start = Instant::now();
    for index in 0..1_000_000 {
        let measured = Instant::now();
        let prepared = roots
            .iter()
            .map(|root| grants.begin_preparation(1, Some(*root)))
            .collect::<Result<Vec<_>, _>>()?;
        for reservation in &prepared {
            let grant = grants.issue_prepared_folder(reservation, path.clone(), evidence.clone())?;
            black_box(grants.take_folder(grant)?);
        }
        if index >= 200 {
            samples.push(measured.elapsed().as_secs_f64() * 1_000_000.0);
        }
        if samples.len() >= 10_000 && start.elapsed() >= Duration::from_secs(2) {
            break;
        }
    }
    let duration = start.elapsed().as_secs_f64() * 1_000.0;
    samples.sort_by(f64::total_cmp);
    let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100).saturating_sub(1)];
    Ok(
        json!({"name":format!("reserve-issue-consume-{width}"),"requestCountPerSample":width,"sampleCount":samples.len(),"warmupCount":200,"durationMs":duration,"p50Us":percentile(50),"p95Us":percentile(95),"p99Us":percentile(99),"maxUs":samples.last().copied().ok_or("empty samples")?,"scope":"actual FolderGrants reservation, source-bound issuance and consumption; pre-probed identity; excludes filesystem, IPC, SQLite, scan and GPU"}),
    )
}

#[test]
#[ignore = "optimized local evidence; requires output and machine environment"]
fn optimized_native_folder_preparation_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity is required".into());
    }
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_PREPARATION_BENCH_OUTPUT")?);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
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
    for relative in [
        "apps/desktop/src-tauri/src/folder_admission.rs",
        "apps/desktop/src-tauri/src/folder_admission/preparation.rs",
        "apps/desktop/src-tauri/src/folder_admission/bench.rs",
        "apps/desktop/src-tauri/src/library_commands.rs",
        "apps/desktop/src-tauri/src/source_query_commands.rs",
    ] {
        fingerprint.update(relative.as_bytes());
        fingerprint.update(std::fs::read(root.join(relative))?);
    }
    let report = json!({"schemaVersion":1,"benchmark":"native-folder-preparation","phase":"after","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"machine":machine,"architecture":std::env::consts::ARCH,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":[scenario(1)?,scenario(24)?],"qualification":"new pre-issuance control protocol; no historical comparable report; observational cost only, no full command, slow-volume, throughput, frame or release qualification; no existing budget changed"});
    std::fs::create_dir_all(output.parent().ok_or("output parent missing")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
