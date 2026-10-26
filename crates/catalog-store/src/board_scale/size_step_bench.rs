//! Optimized catalogue portion of an accessible size step, using the real production IO methods.
use crate::{BoardCommand, BoardSelectionToken, CatalogStore};
use rusqlite::params;
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Files whose bytes the report hashes for provenance.
const PROVENANCE_SOURCES: &[&str] = &[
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
    "crates/catalog-store/src/board_scale.rs",
    "crates/catalog-store/src/board_scale/size_step_bench.rs",
    "crates/catalog-store/src/board_operations.rs",
    "crates/catalog-store/src/board_selection.rs",
    "crates/catalog-store/src/board_translation.rs",
    "crates/catalog-store/migrations/0026_board_size_history.sql",
    "apps/desktop/src-tauri/src/viewport-board-scale.rs",
    "apps/desktop/src-tauri/src/viewport-board-gesture.rs",
    "apps/desktop/src-tauri/src/viewport-board.rs",
    "apps/desktop/src-tauri/src/lib.rs",
    "apps/desktop/src-tauri/src/viewport_host.rs",
    "apps/desktop/src-tauri/src/viewport_host/board.rs",
    "apps/desktop/src-tauri/src/viewport_host/board-gesture.rs",
    "Cargo.lock",
];
#[test]
#[ignore = "optimized size-step catalogue report; explicit output and machine required"]
fn optimized_board_size_step_report() -> Result<(), Box<dyn std::error::Error>> {
    use std::{path::PathBuf, time::Instant};
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_SIZE_STEP_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let mut scenarios = Vec::new();
    for count in [1_u32, 1000, 50000] {
        let mut store = CatalogStore::open_in_memory(false)?;
        let board = Uuid::new_v4();
        store.apply_board_operation(
            board,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Synthetic".into(),
            },
            1,
        )?;
        {
            let tx = store.connection.transaction()?;
            {
                let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20,100,100,?4,'{\"text\":\"Synthetic\"}',1)")?;
                for index in 0..count {
                    insert.execute(params![Uuid::new_v4(), board, f64::from(index) * 120.0, index])?;
                }
            }
            tx.commit()?;
        }
        let mut prepare = Vec::new();
        let mut write = Vec::new();
        let mut metadata = Vec::new();
        let mut total = Vec::new();
        let iterations = if count == 50000 { 16 } else { 128 };
        let started = Instant::now();
        for index in 0..iterations {
            let revision = store.board_document(board)?.revision;
            let tick = Instant::now();
            let stage = Instant::now();
            let selection = BoardSelectionToken::all();
            let snapshot = store.board_selection_snapshot(board, revision, &selection)?;
            assert_eq!(
                store
                    .board_translation_targets(board, revision, &selection)?
                    .len(),
                usize::try_from(count)?
            );
            let bounds = snapshot.bounds.ok_or("missing scale bounds")?;
            let anchor = [
                (bounds.min_x + bounds.max_x) * 0.5,
                (bounds.min_y + bounds.max_y) * 0.5,
            ];
            prepare.push(stage.elapsed().as_secs_f64() * 1000.0);
            let stage = Instant::now();
            let receipt = store.apply_board_operation_guarded(
                board,
                revision,
                Uuid::new_v4(),
                &BoardCommand::ScaleSelection {
                    selection: selection.clone(),
                    anchor,
                    factor: if index % 2 == 0 { 1.1 } else { 0.9 },
                },
                2,
                || Ok(()),
            )?;
            write.push(stage.elapsed().as_secs_f64() * 1000.0);
            let stage = Instant::now();
            let (doc, _, nodes) = store.board_document_status(board)?;
            assert_eq!(nodes, usize::try_from(count)?);
            assert_eq!(doc.revision, receipt.current_revision);
            assert_eq!(
                store
                    .board_selection_snapshot(board, doc.revision, &selection)?
                    .count,
                usize::try_from(count)?
            );
            metadata.push(stage.elapsed().as_secs_f64() * 1000.0);
            total.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        for (name, mut samples) in [
            ("prepare", prepare),
            ("write", write),
            ("metadata", metadata),
            ("total", total),
        ] {
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("size-step-{name}-{count}"),"nodeCount":count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"scope":"production catalogue selection/eligible-membership preparation, guarded resize transaction, header and authoritative selection metadata in memory; excludes durable disk, native host locks/preview, IPC, GPU and frames"}));
        }
    }
    let mut fp = Sha256::new();
    for file in PROVENANCE_SOURCES {
        fp.update(file.as_bytes());
        fp.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("git provenance unavailable".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-size-step-catalogue","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"sourceFiles":PROVENANCE_SOURCES,"sourceFingerprint":format!("{:x}",fp.finalize()),"hostWorkloadsControlled":false,"baselineAvailable":false,"existingBudgetChanged":false,"scenarios":scenarios});
    std::fs::create_dir_all(output.parent().ok_or("output directory required")?)?;
    std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
