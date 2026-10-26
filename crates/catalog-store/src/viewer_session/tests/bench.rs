use super::*;
use std::{path::PathBuf, time::Instant};

/// Files whose bytes the report hashes for provenance.
const PROVENANCE_SOURCES: &[&str] = &[
    "crates/catalog-store/src/viewer_session.rs",
    "crates/catalog-store/src/viewer_session/tests.rs",
    "crates/catalog-store/src/viewer_session/tests/bench.rs",
    "crates/catalog-store/src/lib.rs",
    "crates/catalog-store/src/assets.rs",
    "crates/catalog-store/src/canvas.rs",
    "crates/catalog-store/src/browse.rs",
    "crates/catalog-store/src/cache.rs",
    "crates/catalog-store/src/collections.rs",
    "crates/catalog-store/src/file_type.rs",
    "crates/catalog-store/src/geometry.rs",
    "crates/catalog-store/src/rename.rs",
    "crates/catalog-store/src/scan.rs",
    "crates/catalog-store/src/schema.rs",
    "crates/catalog-store/src/search.rs",
    "crates/catalog-store/src/storage.rs",
    "crates/catalog-store/src/board_selection.rs",
    "crates/catalog-store/src/board_operations.rs",
    "crates/catalog-store/migrations/0028_viewer_session.sql",
    "Cargo.lock",
];

fn statistics(name: &str, samples: &[f64], duration: f64) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":duration,
        "p50Ms":percentile(50),"p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":sorted.last(),"samplesMs":samples})
}
fn measure(
    name: &str,
    mut action: impl FnMut() -> TestResult,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut samples = Vec::new();
    let start = Instant::now();
    for _ in 0..128 {
        let tick = Instant::now();
        action()?;
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(statistics(name, &samples, start.elapsed().as_secs_f64() * 1000.0))
}

fn measure_cold(
    prefix: &str,
    config: &CatalogStoreConfig,
    board: Uuid,
    count: u32,
    request: &mut ViewerSessionCheckpoint,
) -> Result<[serde_json::Value; 2], Box<dyn std::error::Error>> {
    let checkpoint = measure(
        &format!("{prefix}-cold-checkpoint-including-open-and-reservation"),
        || {
            let mut cold = CatalogStore::open(config)?;
            request.generation = cold.reserve_viewer_session_generation()?;
            let document = cold.board_document(board)?;
            request.board = Some(ViewerSessionBoardCheckpoint {
                camera_mode: ViewerSessionCameraMode::Document,
                expected_revision: document.revision,
                camera: BoardCamera::new(
                    document.camera.x - 1.0,
                    document.camera.y,
                    document.camera.log2_zoom,
                )?,
            });
            cold.checkpoint_viewer_session(request)?;
            Ok(())
        },
    )?;
    let restore = measure(
        &format!("{prefix}-cold-read-session-including-open-and-restore"),
        || {
            let mut cold = CatalogStore::open(config)?;
            assert_eq!(
                restored_board(&mut cold)?.selection.snapshot.count,
                usize::try_from(count)?
            );
            Ok(())
        },
    )?;
    Ok([checkpoint, restore])
}

#[test]
#[ignore = "optimized SQLite checkpoint/restore benchmark; explicit output and machine required"]
fn optimized_viewer_session_report() -> TestResult {
    if cfg!(debug_assertions) {
        return Err("release required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SESSION_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid benchmark provenance".into());
    }
    let mut scenarios = Vec::new();
    for count in [0, 1_000, 100_000_u32] {
        let dir = tempfile::tempdir()?;
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
            dir.path().join("bench.sqlite3"),
        ))?;
        let board = create(&mut store)?;
        let mut explicit = BoardSelectionToken::default();
        let tx = store.connection.transaction()?;
        {
            let mut statement=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,'note',?3,0,10,10,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 1..=count {
                let id = BoardNodeId::new(Uuid::from_u128(u128::from(index)))?;
                statement.execute(params![id.uuid(), board, f64::from(index)])?;
                explicit.point(Some(id), true)?;
            }
        }
        tx.commit()?;
        for (kind, predicate) in [("all", BoardSelectionToken::all()), ("explicit", explicit)] {
            let mut request = checkpoint(&mut store, board)?;
            request.destination = ViewerSessionDestination::Board {
                id: board,
                selection: predicate.clone(),
                active: None,
            };
            store.checkpoint_viewer_session(&request)?;
            let prefix = format!("{count}-{kind}");
            scenarios.push(measure(&format!("{prefix}-reserve"), || {
                store.reserve_viewer_session_generation()?;
                Ok(())
            })?);
            scenarios.push(measure(&format!("{prefix}-existing-selection-snapshot"), || {
                let revision = store.board_document(board)?.revision;
                assert_eq!(
                    store.board_selection_snapshot(board, revision, &predicate)?.count,
                    usize::try_from(count)?
                );
                Ok(())
            })?);
            scenarios.push(measure(&format!("{prefix}-restore-predicate"), || {
                assert_eq!(
                    store
                        .restore_board_selection(board, &predicate, None)?
                        .snapshot
                        .count,
                    usize::try_from(count)?
                );
                Ok(())
            })?);
            scenarios.push(measure(
                &format!("{prefix}-checkpoint-including-reservation"),
                || {
                    request.generation = store.reserve_viewer_session_generation()?;
                    let document = store.board_document(board)?;
                    request.board = Some(ViewerSessionBoardCheckpoint {
                        camera_mode: ViewerSessionCameraMode::Document,
                        expected_revision: document.revision,
                        camera: BoardCamera::new(
                            document.camera.x - 1.0,
                            document.camera.y,
                            document.camera.log2_zoom,
                        )?,
                    });
                    store.checkpoint_viewer_session(&request)?;
                    Ok(())
                },
            )?);
            scenarios.push(measure(&format!("{prefix}-read-session-and-restore"), || {
                assert_eq!(
                    restored_board(&mut store)?.selection.snapshot.count,
                    usize::try_from(count)?
                );
                Ok(())
            })?);
            scenarios.push(measure(&format!("{prefix}-existing-camera-operation"), || {
                let document = store.board_document(board)?;
                store.apply_board_operation(
                    board,
                    document.revision,
                    Uuid::new_v4(),
                    &BoardCommand::SaveCamera {
                        camera: BoardCamera::new(
                            document.camera.x - 1.0,
                            document.camera.y,
                            document.camera.log2_zoom,
                        )?,
                    },
                    20,
                )?;
                Ok(())
            })?);
            if count == 100_000 && kind == "explicit" {
                let config = CatalogStoreConfig::local_default(dir.path().join("bench.sqlite3"));
                scenarios.extend(measure_cold(&prefix, &config, board, count, &mut request)?);
            }
        }
    }
    let mut fingerprint = Sha256::new();
    for file in PROVENANCE_SOURCES {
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
        return Err("missing git provenance".into());
    }
    let report = serde_json::json!({"benchmark":"viewer-session-catalogue","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),
        "gitDirty":!dirty.stdout.is_empty(),"machine":machine,"sourceFiles":PROVENANCE_SOURCES,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),
        "scenarios":scenarios,"hostWorkloadsControlled":false,"existingBudgetChanged":false,
        "scope":"Synthetic local WAL catalogue: first 36 scenarios use warm repeated operations; two explicitly named cold scenarios include fresh connection open; existing snapshot and SaveCamera controls on the same corpus. Checkpoint includes reservation, envelope construction, revision read, selection validation and commit. Full restore includes metadata decoding, canonical selection normalization and document read. No native IPC, renderer, gesture-idle scheduling or full application restart. No prior session implementation; controls isolate existing costs, not equivalent end-to-end behavior."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
