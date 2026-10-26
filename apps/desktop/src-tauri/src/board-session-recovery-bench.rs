use super::*;
use crate::{
    board_session_tracking::CaptureStamp,
    board_write_registry::{
        BoardWriteRegistry,
        session::action::{Actions, Kind, Request},
    },
    native_admission::WritePermit,
    viewport_board_runtime::{BoardContext, BoardWindow},
};
use catalog_store::{
    BoardSelectionToken, CatalogStoreConfig, ViewerSessionBoardCheckpoint, ViewerSessionCameraMode,
    ViewerSessionDestination,
};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "optimized recovery action lifecycle; explicit output and machine required"]
async fn optimized_recovery_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_RECOVERY_BENCH_OUTPUT")?);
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
        let actions = Arc::new(Actions::default());
        for (kind, selection) in [("all", BoardSelectionToken::all()), ("explicit", explicit)] {
            let mut samples = Vec::new();
            let scenario_start = Instant::now();
            for _ in 0..128 {
                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
                let camera = store.board_viewport_document(id, revision)?.camera;
                let installation = Uuid::new_v4();
                let mut draft = Draft {
                    destination: ViewerSessionDestination::Board {
                        id,
                        selection: selection.clone(),
                        active: None,
                    },
                    board: Some(ViewerSessionBoardCheckpoint {
                        camera_mode: ViewerSessionCameraMode::Document,
                        expected_revision: revision + 1,
                        camera,
                    }),
                    activation_id: None,
                    capture_stamp: Some(CaptureStamp::initial(installation)),
                    saved_at_ms: 42,
                };
                let mut rejected = registry.admit_session(
                    draft.clone(),
                    WritePermit::Activity(registry.admission.activity()?),
                )?;
                let target = rejected.action_capture()?.target;
                assert!(rejected.apply(&mut store).is_err());
                drop(rejected);
                drop(store);
                let registry = Arc::clone(&registry);
                let path = path.clone();
                let tick = Instant::now();
                // Include one real shared action, its owned producer, admission and blocking work.
                actions
                    .run(
                        Request {
                            kind: Kind::Recover,
                            target,
                        },
                        move || async move {
                            registry.check_session_recovery(target)?;
                            let departure = registry.admission.recover().map_err(|_| Failure::Busy)?;
                            let phase = departure
                                .drain(Duration::from_secs(5))
                                .await
                                .map_err(|_| Failure::Busy)?;
                            tokio::task::spawn_blocking(move || {
                                let reservation =
                                    registry.reserve_recovery(target, WritePermit::Departure(phase))?;
                                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
                                    .map_err(|_| Failure::Unavailable)?;
                                let ViewerSessionDestination::Board { selection, .. } = &draft.destination
                                else {
                                    return Err(Failure::Invalid);
                                };
                                let restored = store
                                    .restore_board_selection(id, selection, None)
                                    .map_err(|_| Failure::Unavailable)?;
                                draft.destination = ViewerSessionDestination::Board {
                                    id,
                                    selection: restored.token,
                                    active: restored.active,
                                };
                                draft
                                    .board
                                    .as_mut()
                                    .ok_or(Failure::Unavailable)?
                                    .expected_revision = restored.snapshot.revision;
                                let mut window = BoardWindow::new(BoardContext {
                                    id,
                                    revision,
                                    scope_generation: 1,
                                });
                                window.set_session_activation(installation);
                                let prepared = reservation.prepare(draft)?;
                                let (installed, ()) = prepared.install(&departure, || {
                                    window.set_revision(restored.snapshot.revision, false);
                                })?;
                                installed.finish(&mut store, |_, _, stamp| {
                                    window
                                        .session_tracking
                                        .as_mut()
                                        .ok_or("tracking")?
                                        .acknowledge(stamp)?;
                                    Ok(())
                                })
                            })
                            .await
                            .map_err(|_| Failure::Unavailable)?
                        },
                    )
                    .await?;
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            }
            let mut stats =
                super::super::bench::statistics(&format!("cold-{count}-{kind}-recovery-action"), &samples);
            stats["wallDurationMs"] = serde_json::json!(scenario_start.elapsed().as_secs_f64() * 1000.0);
            scenarios.push(stats);
        }
    }
    let Provenance {
        files,
        fingerprint,
        git,
        dirty,
    } = provenance(&root)?;
    let report = serde_json::json!({
        "benchmark":"native-board-recovery-action", "releaseBuild":true,
        "gitSha":git, "gitDirty":dirty, "machine":machine,
        "sourceFiles":files,"sourceFingerprint":fingerprint,
        "durationMs":started.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,
        "scope":"128 samples per case. Seed rejection and initial capture clone excluded. Includes shared action scheduling, uncontended conditional departure, blocking task, cold SQLite connection, whole-document selection restoration, immutable recovery binding, BoardWindow revision install, checkpoint and local tracking acknowledgement. Camera unchanged. Excludes real host lock/GPU/window, rendering, IPC, publication transport, contention and coalesced duplicate callers; not native end-to-end qualification or a budget pass."
    });
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

struct Provenance {
    files: Vec<&'static str>,
    fingerprint: String,
    git: String,
    dirty: bool,
}

fn provenance(root: &std::path::Path) -> Result<Provenance, Box<dyn std::error::Error>> {
    let files = [
        "apps/desktop/src-tauri/src/board-session-action.rs",
        "apps/desktop/src-tauri/src/board-session-recovery.rs",
        "apps/desktop/src-tauri/src/board-session-recovery-bench.rs",
        "apps/desktop/src-tauri/src/board-session-reservation.rs",
        "apps/desktop/src-tauri/src/board-session-outcome.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-session-write-bench.rs",
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/viewport-session-action.rs",
        "apps/desktop/src-tauri/src/viewport_host/session-recovery.rs",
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
        .current_dir(root)
        .output()?;
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()?;
    if !git.status.success() || !dirty.status.success() {
        return Err("git provenance unavailable".into());
    }
    Ok(Provenance {
        files: files.to_vec(),
        fingerprint: format!("{:x}", fingerprint.finalize()),
        git: String::from_utf8(git.stdout)?.trim().to_owned(),
        dirty: !dirty.stdout.is_empty(),
    })
}
