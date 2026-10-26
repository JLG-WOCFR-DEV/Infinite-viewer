use super::*;
use crate::{BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect};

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
    "crates/catalog-store/src/board_documents.rs",
    "crates/catalog-store/src/board_operations.rs",
    "crates/catalog-store/src/board_node_operations.rs",
    "crates/catalog-store/src/board_operations/bench.rs",
    "crates/catalog-store/migrations/0023_board_operations.sql",
    "crates/catalog-store/src/board_spatial.rs",
    "crates/catalog-store/migrations/0024_board_spatial_index.sql",
    "Cargo.lock",
];
#[test]
#[ignore = "optimized bounded document operations; explicit output and machine required"]
fn optimized_board_operations_report() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_OPERATIONS_BENCH_OUTPUT")?);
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
        for operation in ["page-256", "transform-undo-redo", "duplicate-retry"] {
            let duplicate = Uuid::new_v4();
            let expected = store.board_document(board)?.revision;
            let original = BoardCommand::SaveCamera {
                camera: BoardCamera::new(10.0, 20.0, 1.0)?,
            };
            store.apply_board_operation(board, expected, duplicate, &original, 1)?;
            let started = Instant::now();
            let mut samples = Vec::new();
            for index in 0..2000_u32 {
                let tick = Instant::now();
                match operation {
                    "page-256" => {
                        let page = store.board_nodes_page(board, None, 256)?;
                        assert_eq!(page.nodes.len(), 256);
                        std::hint::black_box(page);
                    }
                    "duplicate-retry" => {
                        assert!(
                            store
                                .apply_board_operation(board, expected, duplicate, &original, 2)?
                                .replayed
                        );
                    }
                    "transform-undo-redo" => {
                        for command in [
                            BoardCommand::EditNodes {
                                mutations: vec![BoardNodeMutation::Transform {
                                    id: target,
                                    transform: BoardTransform {
                                        rect: CanvasRect::new(
                                            f64::from(index % 100) + 1.0,
                                            20.0,
                                            320.0,
                                            160.0,
                                        )?,
                                        rotation_degrees: 0.0,
                                        crop: None,
                                    },
                                }],
                            },
                            BoardCommand::Undo,
                            BoardCommand::Redo,
                        ] {
                            let revision = store.board_document(board)?.revision;
                            store.apply_board_operation(board, revision, Uuid::new_v4(), &command, 2)?;
                        }
                    }
                    _ => return Err("unknown scenario".into()),
                }
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                if samples.len() >= 128 && started.elapsed() >= Duration::from_secs(1) {
                    break;
                }
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |quantile: usize| samples[(samples.len() * quantile).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{operation}-{count}"),"nodeCount":count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"scope":"warmed in-memory SQLite metadata through production operation APIs; no source image bytes, disk durability, IPC, GPU or frame measurement"}));
        }
    }
    let mut fingerprint = Sha256::new();
    for path in PROVENANCE_SOURCES {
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
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"bounded-board-operations","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":PROVENANCE_SOURCES,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"machine":machine,"hostWorkloadsControlled":false,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"scenarios":scenarios,"qualification":"new document command API with no comparable historical implementation; existing budgets unchanged; renderer/native and disk durability qualification remain separate"});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
