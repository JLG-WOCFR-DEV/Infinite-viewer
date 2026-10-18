//! Paired Document/View costs through the same native owner, with changed camera in both modes.
use super::*;
use catalog_store::{BoardCamera, BoardSelectionToken, CatalogStoreConfig, ViewerSessionCameraMode};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

fn measure(count: u32) -> Result<(serde_json::Value, Vec<serde_json::Value>), Box<dyn std::error::Error>> {
    let mut scenarios = Vec::new();
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite");
    let fixture_start = Instant::now();
    let (id, explicit, mut revision) = super::bench::fixture(&path, count)?;
    let fixture =
        serde_json::json!({"nodeCount":count,"durationMs":fixture_start.elapsed().as_secs_f64()*1000.0});
    let registry = Arc::new(BoardWriteRegistry::default());
    for (kind, selection) in [("all", BoardSelectionToken::all()), ("explicit", explicit)] {
        let scenario_start = Instant::now();
        let mut samples = [Vec::new(), Vec::new()];
        for sample in 1_u32..=128 {
            for variant in if sample % 2 == 0 { [0, 1] } else { [1, 0] } {
                let mode = if variant == 0 {
                    ViewerSessionCameraMode::Document
                } else {
                    ViewerSessionCameraMode::View
                };
                let draft = Draft {
                    destination: ViewerSessionDestination::Board {
                        id,
                        selection: selection.clone(),
                        active: None,
                    },
                    board: Some(ViewerSessionBoardCheckpoint {
                        expected_revision: revision,
                        camera: BoardCamera::new(
                            f64::from(sample),
                            if variant == 0 { 0.0 } else { 1.0 },
                            1.0,
                        )?,
                        camera_mode: mode,
                    }),
                    activation_id: None,
                    capture_stamp: None,
                    saved_at_ms: i64::from(sample) + 10,
                };
                let tick = Instant::now();
                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
                let mut operation =
                    registry.admit_session(draft, WritePermit::Activity(registry.admission.activity()?))?;
                let receipt = operation.apply(&mut store)?;
                operation.acknowledge(|_, _| Ok(()))?;
                drop(store);
                samples[variant].push(tick.elapsed().as_secs_f64() * 1000.0);
                let expected = revision + u64::from(mode == ViewerSessionCameraMode::Document);
                assert_eq!(receipt.current_revision, Some(expected));
                assert_eq!(
                    receipt.camera_revision.is_some(),
                    mode == ViewerSessionCameraMode::Document
                );
                revision = expected;
            }
        }
        let pair_wall_ms = scenario_start.elapsed().as_secs_f64() * 1000.0;
        for (variant, values) in ["document", "view"].into_iter().zip(samples) {
            let mut stats = super::bench::statistics(&format!("cold-{count}-{kind}-{variant}"), &values);
            stats["pairWallDurationMs"] = serde_json::json!(pair_wall_ms);
            scenarios.push(stats);
        }
    }
    Ok((fixture, scenarios))
}

#[test]
#[ignore = "optimized view/document checkpoint comparison; explicit output and machine required"]
fn optimized_session_view_mode_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_NATIVE_SESSION_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let started = Instant::now();
    let mut fixtures = Vec::new();
    let mut scenarios = Vec::new();
    for count in [1_000, 100_000] {
        let (fixture, samples) = measure(count)?;
        fixtures.push(fixture);
        scenarios.extend(samples);
    }
    let files = [
        "apps/desktop/src-tauri/src/board-session-view-bench.rs",
        "apps/desktop/src-tauri/src/board-session-write-bench.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "crates/catalog-store/src/viewer-session.rs",
        "crates/catalog-store/src/board-selection.rs",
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
    let report = serde_json::json!({"benchmark":"session-camera-modes", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"durationMs":started.elapsed().as_secs_f64()*1000.0,
        "fixtures":fixtures,"hostWorkloadsControlled":false,"existingBudgetChanged":false,"scenarios":scenarios,
        "scope":"Paired Document/View cold connection+native owner admission+active normalization+reservation+changed-camera checkpoint+ack; alternating pair order, 128 samples each. Fixture construction timed separately. Excludes capture clone, host/GPU, native publication transport, IPC, automatic scheduling, contention and window closure. Same-build mode comparison, not a historical performance regression claim."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
