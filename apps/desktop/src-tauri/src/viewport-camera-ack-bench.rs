use super::camera_ack_tests::{camera, fixture, page, save};
use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "optimized camera acknowledgement benchmark; explicit provenance required"]
fn optimized_camera_ack_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_CAMERA_ACK_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let mut scenarios = Vec::new();
    for name in [
        "unchanged-complete",
        "camera-partial-256",
        "camera-truncated-1024",
    ] {
        let (mut store, mut template) = fixture(if name == "unchanged-complete" { 256 } else { 1280 })?;
        page(&mut store, &mut template)?;
        if name == "camera-truncated-1024" {
            for _ in 0..3 {
                page(&mut store, &mut template)?;
            }
        }
        let context = template.context;
        let receipt = save(&mut store, context)?;
        let changed = name != "unchanged-complete";
        let revision = if changed {
            receipt.current_revision
        } else {
            context.revision
        };
        let proof = if changed { receipt.camera_revision } else { None };
        let mut samples = Vec::new();
        let mut retained = 0;
        let started = Instant::now();
        for _ in 0..256 {
            let mut window = BoardWindow::new(context);
            window.nodes.clone_from(&template.nodes);
            window.overview.clone_from(&template.overview);
            window.bounds = template.bounds;
            window.cursor.clone_from(&template.cursor);
            window.phase = template.phase;
            window.truncated = template.truncated;
            let pending = window.request(camera());
            let tick = Instant::now();
            let acknowledged = window.acknowledge_camera_revision(context, revision, proof);
            std::hint::black_box((acknowledged, &window, &pending));
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            retained = window.nodes.len();
            assert!(acknowledged);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        let mut sorted = samples.clone();
        sorted.sort_by(f64::total_cmp);
        let p = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
        scenarios.push(
            serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":duration,
            "p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":sorted.last(),"samplesMs":samples,
            "residentBefore":template.nodes.len(),"residentAfter":retained}),
        );
    }
    let files = [
        "apps/desktop/src-tauri/src/viewport-board-runtime.rs",
        "apps/desktop/src-tauri/src/viewport-camera-ack-tests.rs",
        "apps/desktop/src-tauri/src/viewport-camera-ack-bench.rs",
        "crates/catalog-store/src/board_operations.rs",
        "crates/catalog-store/src/board_spatial.rs",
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
        return Err("git provenance unavailable".into());
    }
    let report = serde_json::json!({"benchmark":"native-camera-acknowledgement", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(), "gitDirty":!dirty.stdout.is_empty(), "machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}", fingerprint.finalize()),"scenarios":scenarios,
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,
        "scope":"CPU acknowledgement with real catalogue-derived resident fixtures; SQLite fixture setup excluded from samples and duration; window cloning excluded from samples but included in duration. No IPC, host/GPU or full-frame qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
