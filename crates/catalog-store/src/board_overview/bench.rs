use super::*;
use crate::BoardCommand;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "optimized overview report; explicit machine and artifact output required"]
fn optimized_board_overview_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_OVERVIEW_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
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
                name: "Synthetic overview".into(),
            },
            1,
        )?;
        let tx = store.connection.transaction()?;
        let group = Uuid::new_v4();
        tx.execute("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,updated_at) VALUES (?1,?2,'group',0,0,10,10,1)",params![group,board])?;
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,parent_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,?3,'note',?4,?5,320,160,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 0..count {
                insert.execute(params![
                    Uuid::new_v4(),
                    board,
                    group,
                    f64::from(u32::try_from(index % 100)?) * 340.0,
                    f64::from(u32::try_from(index / 100)?) * 200.0
                ])?;
            }
        }
        tx.commit()?;
        let region = BoardSpatialBounds {
            min_x: -1.0,
            max_x: 34_000.0,
            min_y: -1.0,
            max_y: f64::from(u32::try_from(count.div_ceil(100))?) * 200.0,
        };
        for name in ["wide-visible", "dense-visible", "collapsed"] {
            if name == "dense-visible" {
                store
                    .connection
                    .execute("UPDATE board_nodes SET x=0,y=0 WHERE board_id=?1", [board])?;
            }
            if name == "collapsed" {
                store
                    .connection
                    .execute("UPDATE board_nodes SET collapsed=1 WHERE id=?1", [group])?;
            }
            for _ in 0..4 {
                std::hint::black_box(store.board_overview(board, 0, region, 64, 32)?);
            }
            let started = Instant::now();
            let mut samples = Vec::new();
            let mut cell_count = 0;
            while samples.len() < 2000 && (samples.len() < 128 || started.elapsed().as_secs_f64() < 1.0) {
                let tick = Instant::now();
                let overview = store.board_overview(board, 0, region, 64, 32)?;
                let elapsed = tick.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(
                    overview.visible_nodes,
                    if name == "collapsed" {
                        1
                    } else {
                        u32::try_from(count + 1)?
                    }
                );
                assert_eq!(
                    overview.cells.iter().map(|c| c.count).sum::<u32>(),
                    overview.visible_nodes
                );
                assert!(overview.cells.len() <= 2048);
                cell_count = overview.cells.len();
                std::hint::black_box(overview);
                samples.push(elapsed);
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{name}-{count}"),"nodeCount":count+1,"overviewCells":cell_count,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":4}));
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
        "crates/catalog-store/src/board_overview.rs",
        "crates/catalog-store/src/board_overview/bench.rs",
        "crates/catalog-store/src/board_visible_extent.rs",
        "crates/catalog-store/src/board_spatial.rs",
        "crates/catalog-store/migrations/0024_board_spatial_index.sql",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for file in source_files {
        fingerprint.update(file.as_bytes());
        fingerprint.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"board-overview","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"warmed in-memory SQLite production aggregation of all visible exact candidates into <=2048 cells; 1k/10k/50k synthetic notes under one group, wide/dense/collapsed cases; excludes deep hierarchy, media, disk, IPC, GPU and complete frames","baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
