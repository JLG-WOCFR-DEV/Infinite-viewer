//! Metadata refresh cost, including a fresh connection; no host or IPC timing is claimed.
use crate::{
    board_session_producer::View,
    board_session_refresh::{Document, Identity},
    board_session_tracking::CaptureStamp,
    viewport_board_runtime::BoardContext,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
use uuid::Uuid;

#[test]
#[ignore = "optimized read-only session refresh; explicit output and machine required"]
fn optimized_session_refresh_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SESSION_REFRESH_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let started = Instant::now();
    let mut scenarios = Vec::new();
    let mut fixtures = Vec::new();
    for count in [1_000, 100_000] {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("catalog.sqlite");
        let construction = Instant::now();
        let (id, _, revision) = super::bench::fixture(&path, count)?;
        fixtures.push(serde_json::json!({"nodeCount": count, "durationMs": construction.elapsed().as_secs_f64()*1000.0}));
        let identity = Identity {
            board_id: id,
            installation_id: Uuid::new_v4(),
        };
        let view = View {
            context: BoardContext {
                id,
                revision,
                scope_generation: 1,
            },
            installation: identity.installation_id,
            stamp: Some(CaptureStamp::initial(identity.installation_id)),
            dirty: false,
            moving: false,
            stream_input: None,
        };
        let mut samples = Vec::new();
        for _ in 0..128 {
            let tick = Instant::now();
            let fence = identity.capture(Some(view))?;
            let store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
            let document = Document::read(&store, id)?;
            fence.validate(Some(view), &document)?;
            let bytes = serde_json::to_vec(&document)?;
            assert_eq!(document.node_count, usize::try_from(count)?);
            assert!(bytes.len() < 1_024);
            drop(store);
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        scenarios.push(super::bench::statistics(
            &format!("cold-refresh-{count}"),
            &samples,
        ));
    }
    let files = [
        "apps/desktop/src-tauri/src/board-session-refresh.rs",
        "apps/desktop/src-tauri/src/viewport-session-refresh.rs",
        "apps/desktop/src-tauri/src/board-session-refresh-bench.rs",
        "apps/desktop/src-tauri/src/board-session-write-bench.rs",
        "crates/catalog-store/src/board-documents.rs",
        "crates/catalog-store/src/board-operations.rs",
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
    let report = serde_json::json!({"benchmark":"session-metadata-refresh", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"durationMs":started.elapsed().as_secs_f64()*1000.0,
        "fixtures":fixtures,"hostWorkloadsControlled":false,"existingBudgetChanged":false,"scenarios":scenarios,
        "scope":"Fresh SQLite connection + snapshot metadata/history/node count + installation/capture fences + document JSON; 128 samples per synthetic board. Excludes host/registry locks, cached selection, semantic status, IPC transport, scheduling, GPU and user interactions. No historical comparison or budget qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
