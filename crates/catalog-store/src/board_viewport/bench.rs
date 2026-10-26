use super::*;
use crate::BoardCommand;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::{Duration, Instant};
#[test]
#[ignore = "optimized spatial metadata report; explicit output and machine required"]
fn optimized_board_viewport_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_VIEWPORT_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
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
                name: "Synthetic spatial board".into(),
            },
            1,
        )?;
        let tx = store.connection.transaction()?;
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,?4,320,160,?5,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 0..count {
                insert.execute(params![
                    Uuid::new_v4(),
                    board,
                    f64::from(u32::try_from(index % 100)?) * 340.0,
                    f64::from(u32::try_from(index / 100)?) * 200.0,
                    i64::try_from(index)?
                ])?;
            }
        }
        tx.commit()?;
        let global = store
            .board_spatial_extent(board, 0)?
            .bounds
            .ok_or("missing global bounds")?;
        let last_y = f64::from(u32::try_from((count - 1) / 100)?) * 200.0 + 160.0;
        assert_eq!(global.max_y.to_bits(), last_y.to_bits());
        for scenario in [
            "sparse-regions",
            "global-extent",
            "wide-page-256",
            "dense-page-256",
        ] {
            if scenario == "dense-page-256" {
                store
                    .connection
                    .execute("UPDATE board_nodes SET x=0,y=0 WHERE board_id=?1", [board])?;
            }
            let started = Instant::now();
            let mut samples = Vec::new();
            let mut maximum_candidates = 0;
            for sample in 0..2000_usize {
                let index = [0, count / 2, count - 1][sample % 3];
                let x = f64::from(u32::try_from(index % 100)?) * 340.0;
                let y = f64::from(u32::try_from(index / 100)?) * 200.0;
                let bounds = if scenario == "sparse-regions" {
                    BoardSpatialBounds {
                        min_x: x - 10.0,
                        max_x: x + 330.0,
                        min_y: y - 10.0,
                        max_y: y + 170.0,
                    }
                } else {
                    BoardSpatialBounds {
                        min_x: -1.0,
                        max_x: global.max_x + 1.0,
                        min_y: -1.0,
                        max_y: global.max_y + 1.0,
                    }
                };
                let tick = Instant::now();
                if scenario == "global-extent" {
                    std::hint::black_box(store.board_spatial_extent(board, 0)?);
                } else {
                    let page = store.board_viewport_page(board, 0, bounds, None, 256)?;
                    maximum_candidates = maximum_candidates.max(page.scanned_candidates);
                    assert_eq!(
                        page.nodes.len(),
                        if scenario == "sparse-regions" { 1 } else { 256 }
                    );
                    std::hint::black_box(page);
                }
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                if samples.len() >= 128 && started.elapsed() >= Duration::from_secs(1) {
                    break;
                }
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{scenario}-{count}"),"nodeCount":count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"maximumCheckedCandidates":maximum_candidates}));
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
        "crates/catalog-store/src/board_node_operations.rs",
        "crates/catalog-store/src/board_operations.rs",
        "crates/catalog-store/src/board_spatial.rs",
        "crates/catalog-store/src/board_viewport/bench.rs",
        "crates/catalog-store/src/board_viewport.rs",
        "crates/catalog-store/src/board_visible_extent.rs",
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
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"board-viewport-metadata","releaseBuild":true,"catalogueSchema":24,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"machine":machine,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"warmed in-memory production viewport projection on root-level note fixtures, f64 intersection and bounded node hydration; excludes source-binding joins, deep hierarchy, disk, IPC, source pixels, GPU and complete frame measurement","qualification":"new spatial API; no equivalent historical implementation and no budget relaxed; SQL sorting may scan every overlapping candidate, so dense and wide pages are explicitly measured"});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
