use super::*;
use crate::BoardNodeId;
#[test]
#[ignore = "optimized native append preparation; explicit output and machine required"]
fn optimized_board_append_report() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_APPEND_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    if machine.is_empty() || !output.starts_with(workspace.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let mut scenarios = Vec::new();
    for count in [1000_usize, 10_000, 50_000] {
        let mut store = CatalogStore::open_in_memory(false)?;
        let board = Uuid::new_v4();
        store.apply_board_operation(
            board,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Synthetic document".into(),
            },
            1,
        )?;
        let target = BoardNodeId::new(Uuid::new_v4())?;
        let tx = store.connection.transaction()?;
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20,320,160,?4,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 0..count {
                let id = if index == 0 { target.uuid() } else { Uuid::new_v4() };
                insert.execute(params![
                    id,
                    board,
                    f64::from(u32::try_from(index % 100)?) * 340.0,
                    i64::try_from(index)?
                ])?;
            }
        }
        tx.commit()?;
        assert_eq!(store.board_nodes_page(board, None, 256)?.nodes.len(), 256);
        let folder = tempfile::tempdir()?;
        let (asset_id, location_key) = super::tests::source(&store, folder.path())?;
        for size in [1_usize, 256] {
            let assets = (0..size)
                .map(|_| {
                    Ok(crate::BoardAppendAsset {
                        id: BoardNodeId::new(Uuid::new_v4())?,
                        asset_id,
                        location_key,
                    })
                })
                .collect::<Result<Vec<_>, CatalogError>>()?;
            let started = Instant::now();
            let mut samples = Vec::new();
            for _ in 0..2000 {
                let tick = Instant::now();
                let tx = store.connection.unchecked_transaction()?;
                let result = crate::board_append::mutations(&tx, board, &assets)?;
                assert_eq!(result.len(), size);
                std::hint::black_box(result);
                tx.commit()?;
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                if samples.len() >= 128 && started.elapsed() >= Duration::from_secs(1) {
                    break;
                }
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("append-prepare-{size}-{count}"),"nodeCount":count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"scope":"production native placement/reference projection inside a warmed SQLite read transaction; excludes mutation commit/history, IPC, decoding, GPU, full frames and disk durability"}));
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
        "crates/catalog-store/src/board_documents.rs",
        "crates/catalog-store/src/board_operations.rs",
        "crates/catalog-store/src/board_node_operations.rs",
        "crates/catalog-store/src/board_operations/bench.rs",
        "crates/catalog-store/src/board_append.rs",
        "crates/catalog-store/src/board_operations/tests.rs",
        "crates/catalog-store/src/board_operations/append_bench.rs",
        "crates/catalog-store/migrations/0023_board_operations.sql",
        "crates/catalog-store/src/board_spatial.rs",
        "crates/catalog-store/migrations/0024_board_spatial_index.sql",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for path in source_files {
        fingerprint.update(path.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(path))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-board-append-preparation","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"machine":machine,"hostWorkloadsControlled":false,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"scenarios":scenarios,"qualification":"new native placement command, no comparable historical implementation; existing budgets unchanged; transaction writes/native/GPU/disk qualification separate"});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
