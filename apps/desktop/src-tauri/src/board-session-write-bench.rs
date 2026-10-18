use super::*;
use catalog_store::{
    BoardCamera, BoardCommand, BoardNodeId, BoardNodeMutation, BoardSelectionToken, BoardTransform,
    CanvasRect, CatalogStoreConfig,
};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;

pub(super) fn statistics(name: &str, samples: &[f64]) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":samples.iter().sum::<f64>(),
        "p50Ms":percentile(50),"p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":sorted.last(),"samplesMs":samples})
}

pub(super) fn fixture(
    path: &Path,
    count: u32,
) -> Result<(Uuid, BoardSelectionToken, u64), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.to_path_buf()))?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Synthetic benchmark".into(),
        },
        1,
    )?;
    let mut selection = BoardSelectionToken::default();
    let mut revision = 0;
    let mut mutations = Vec::new();
    for index in 1..=count {
        let node = BoardNodeId::new(Uuid::from_u128(u128::from(index)))?;
        mutations.push(BoardNodeMutation::AddNote {
            id: node,
            parent: None,
            text: "Synthetic".into(),
            transform: BoardTransform {
                rect: CanvasRect::new(f64::from(index), 0.0, 10.0, 10.0)?,
                rotation_degrees: 0.0,
                crop: None,
            },
        });
        selection.point(Some(node), true)?;
        if mutations.len() == catalog_store::MAX_BOARD_MUTATION_NODES || index == count {
            store.apply_board_operation(
                id,
                revision,
                Uuid::new_v4(),
                &BoardCommand::EditNodes {
                    mutations: std::mem::take(&mut mutations),
                },
                2,
            )?;
            revision += 1;
        }
    }
    Ok((id, selection, revision))
}

fn measure(count: u32) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("catalog.sqlite");
    let (id, explicit, mut revision) = fixture(&path, count)?;
    let registry = Arc::new(BoardWriteRegistry::default());
    let mut scenarios = Vec::new();
    for (kind, selection) in [("all", BoardSelectionToken::all()), ("explicit", explicit)] {
        let mut samples = [Vec::new(), Vec::new()];
        for sample in 1_u32..=128 {
            for variant in if sample % 2 == 0 { [0, 1] } else { [1, 0] } {
                let draft = Draft {
                    destination: ViewerSessionDestination::Board {
                        id,
                        selection: selection.clone(),
                        active: None,
                    },
                    board: Some(ViewerSessionBoardCheckpoint {
                        camera_mode: catalog_store::ViewerSessionCameraMode::Document,
                        expected_revision: revision,
                        camera: BoardCamera::new(
                            f64::from(sample),
                            if variant == 0 { 0.0 } else { 1.0 },
                            1.0,
                        )?,
                    }),
                    activation_id: None,
                    capture_stamp: None,
                    saved_at_ms: i64::from(sample) + 10,
                };
                let tick = Instant::now();
                let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
                let receipt = if variant == 0 {
                    store.board_selection_active(id, revision, &selection, None)?;
                    let checkpoint = ViewerSessionCheckpoint {
                        generation: store.reserve_viewer_session_generation()?,
                        destination: draft.destination,
                        board: draft.board,
                        saved_at_ms: draft.saved_at_ms,
                    };
                    store.checkpoint_viewer_session(&checkpoint)?
                } else {
                    let mut operation = registry
                        .admit_session(draft, WritePermit::Activity(registry.admission.activity()?))?;
                    let receipt = operation.apply(&mut store)?;
                    operation.acknowledge(|_, _| Ok(()))?;
                    receipt
                };
                drop(store);
                samples[variant].push(tick.elapsed().as_secs_f64() * 1000.0);
                revision = receipt.current_revision.ok_or("missing revision")?;
            }
        }
        for (variant, samples) in ["direct", "registered"].into_iter().zip(samples) {
            scenarios.push(statistics(&format!("cold-{count}-{kind}-{variant}"), &samples));
        }
    }
    Ok(scenarios)
}

#[test]
#[ignore = "optimized native session comparison; explicit output and machine required"]
fn optimized_native_session_report() -> Result<(), Box<dyn std::error::Error>> {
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
    let mut scenarios = measure(1_000)?;
    scenarios.extend(measure(100_000)?);
    let files = [
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-session-write-bench.rs",
        "apps/desktop/src-tauri/src/native-admission.rs",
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
    let report = serde_json::json!({"benchmark":"native-session-owner", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"durationMs":started.elapsed().as_secs_f64()*1000.0,
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,"scenarios":scenarios,
        "scope":"Paired cold connection+active normalization+reservation+checkpoint controls with/without native registry. Alternating pair order; 128 samples each. Excludes capture clone, host/GPU, publication transport, IPC, automatic scheduling and actual window closure. No end-to-end qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
