use super::*;
use crate::viewport_board_runtime::{BoardContext, BoardWindow};
use catalog_store::{
    BoardSelectionToken, CatalogStoreConfig, ViewerSessionBoardCheckpoint, ViewerSessionDestination,
};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "optimized activation checkpoint lifecycle; explicit output and machine required"]
async fn optimized_activation_report() -> Result<(), Box<dyn std::error::Error>> {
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
    let mut scenarios = Vec::new();
    for count in [1_000, 100_000] {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("catalog.sqlite");
        let (id, explicit, revision) = super::super::bench::fixture(&path, count)?;
        let registry = Arc::new(BoardWriteRegistry::default());
        for (kind, selection) in [("all", BoardSelectionToken::all()), ("explicit", explicit)] {
            let mut samples = Vec::new();
            let scenario_start = Instant::now();
            for sample in 1_u32..=128 {
                let tick = Instant::now();
                let departure = registry.admission.depart()?;
                let phase = departure.drain(Duration::from_secs(5)).await?;
                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
                let document = store.board_viewport_document(id, revision)?;
                let activation = Uuid::new_v4();
                let context = BoardContext {
                    id,
                    revision,
                    scope_generation: u64::from(sample),
                };
                let draft = Draft {
                    destination: ViewerSessionDestination::Board {
                        id,
                        selection: selection.clone(),
                        active: None,
                    },
                    board: Some(ViewerSessionBoardCheckpoint {
                        camera_mode: catalog_store::ViewerSessionCameraMode::Document,
                        expected_revision: revision,
                        camera: document.camera,
                    }),
                    saved_at_ms: i64::from(sample) + 10,
                    activation_id: Some(activation),
                    capture_stamp: None,
                };
                let prepared = registry.prepare_activation(draft, WritePermit::Departure(phase.clone()))?;
                let mut installed = None;
                let result = store
                    .with_board_revision(id, revision, || {
                        let (operation, window) = prepared.install(&departure, || {
                            let mut window = BoardWindow::new(context);
                            window.set_session_activation(activation);
                            window
                        })?;
                        installed = Some(operation);
                        Ok(window)
                    })
                    .map_err(|e| e.to_string())
                    .and_then(std::convert::identity);
                let mut window = result?;
                installed.ok_or("missing installation")?.finish(
                    &mut store,
                    Ok(()),
                    |_, receipt, identity| {
                        assert_eq!(receipt.current_revision, Some(revision));
                        window.acknowledge_session_activation(identity)
                    },
                )?;
                assert!(!window.needs_session_activation(id)?);
                drop(store);
                drop(phase);
                drop(departure);
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            }
            let mut stats =
                super::super::bench::statistics(&format!("cold-{count}-{kind}-activation"), &samples);
            stats["wallDurationMs"] = serde_json::json!(scenario_start.elapsed().as_secs_f64() * 1000.0);
            scenarios.push(stats);
        }
    }
    let files = [
        "apps/desktop/src-tauri/src/board-session-activation.rs",
        "apps/desktop/src-tauri/src/board-session-activation-bench.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-session-write-bench.rs",
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/viewport-board.rs",
        "apps/desktop/src-tauri/src/viewport-board-runtime.rs",
        "apps/desktop/src-tauri/src/viewport-session-checkpoint.rs",
        "apps/desktop/src-tauri/src/viewport_host/board.rs",
        "crates/catalog-store/src/viewer_session.rs",
        "crates/catalog-store/src/board_selection.rs",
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
    let report = serde_json::json!({
        "benchmark":"native-board-activation", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(), "gitDirty":!dirty.stdout.is_empty(), "machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),
        "durationMs":started.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,
        "scope":"Cold connection, document load, captured selection clone, uncontended departure, prepared ownership, revision transaction, BoardWindow installation marker, checkpoint and local marker acknowledgement. 128 samples per case. Camera unchanged as on new activation. Public command fixture with history. Excludes real host/GPU/window, IPC, transport, rendering and contended drain; no native end-to-end qualification. Not directly comparable to camera-changing owner benchmark."
    });
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
