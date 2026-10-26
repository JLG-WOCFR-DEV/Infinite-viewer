use super::*;
use crate::{BoardCommand, CatalogStore};
use sha2::{Digest, Sha256};
#[test]
#[ignore = "optimized scale transaction report; explicit output and machine required"]
fn optimized_board_scale_report() -> Result<(), Box<dyn std::error::Error>> {
    use std::{path::PathBuf, time::Instant};
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_SCALE_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let mut scenarios = Vec::new();
    for count in [1_u32, 1000, 50_000] {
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
                let mut stmt=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20,100,100,?4,'{\"text\":\"Synthetic\"}',1)")?;
                for index in 0..count {
                    stmt.execute(params![Uuid::new_v4(), board, f64::from(index) * 120.0, index])?;
                }
            }
            tx.commit()?;
        }
        let commands = [
            BoardCommand::ScaleSelection {
                selection: BoardSelectionToken::all(),
                anchor: [0.0, 0.0],
                factor: 1.0005,
            },
            BoardCommand::Undo,
            BoardCommand::Redo,
        ];
        let names = ["scale", "undo", "redo"];
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        let started = Instant::now();
        let iterations = if count == 50_000 { 16 } else { 128 };
        for _ in 0..iterations {
            for (index, command) in commands.iter().enumerate() {
                let rev = store.board_document(board)?.revision;
                let operation = Uuid::new_v4();
                let tick = Instant::now();
                std::hint::black_box(store.apply_board_operation(board, rev, operation, command, 2)?);
                samples[index].push(tick.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        let bytes: i64 = store.connection.query_row(
            "SELECT COALESCE(SUM(byte_count),0) FROM board_history WHERE board_id=?1",
            [board],
            |r| r.get(0),
        )?;
        assert!(bytes <= 32 * 1024 * 1024);
        for (index, samples) in samples.iter_mut().enumerate() {
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{}-{count}",names[index]),"nodeCount":count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":0,"retainedHistoryBytes":bytes,"scope":"production revision check, receipt, hierarchy projection, exact position/dimension history, spatial trigger updates, retention and SQLite transaction in memory; fixture excluded; excludes durable disk, IPC, native preview, GPU and frames"}));
        }
    }
    let source_files = [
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
        "crates/catalog-store/src/board_translation.rs",
        "crates/catalog-store/src/board_scale/bench.rs",
        "crates/catalog-store/src/board_scale.rs",
        "crates/catalog-store/src/board_selection.rs",
        "crates/catalog-store/src/board_operations.rs",
        "crates/catalog-store/src/board_node_operations.rs",
        "crates/catalog-store/src/board_spatial.rs",
        "crates/catalog-store/migrations/0025_board_geometry_history.sql",
        "crates/catalog-store/migrations/0026_board_size_history.sql",
        "crates/catalog-store/migrations/0024_board_spatial_index.sql",
        "Cargo.lock",
    ];
    let mut fp = Sha256::new();
    for name in source_files {
        fp.update(name.as_bytes());
        fp.update(std::fs::read(root.join(name))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-global-board-scale","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fp.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
