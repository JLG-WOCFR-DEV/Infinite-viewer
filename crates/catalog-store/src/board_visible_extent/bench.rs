use super::*;
use crate::BoardCommand;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "optimized visible fit report; explicit machine and artifact destination required"]
fn optimized_board_fit_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_FIT_BENCH_OUTPUT")?);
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
                name: "Synthetic fit".into(),
            },
            1,
        )?;
        let tx = store.connection.transaction()?;
        let group = Uuid::new_v4();
        tx.execute("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,collapsed,updated_at) VALUES (?1,?2,'group',0,0,10,10,0,1)",params![group,board])?;
        let mut ids = Vec::new();
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,parent_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,?3,'note',?4,?5,320,160,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 0..count {
                let id = Uuid::new_v4();
                ids.push(BoardNodeId::new(id)?);
                insert.execute(params![
                    id,
                    board,
                    group,
                    f64::from(u32::try_from(index)?) * 340.0,
                    f64::from(u32::try_from(index)?) * 200.0
                ])?;
            }
        }
        tx.commit()?;
        for name in [
            "all-visible",
            "nodes-1024",
            "all-except-1024",
            "collapsed-children",
        ] {
            if name == "collapsed-children" {
                store
                    .connection
                    .execute("UPDATE board_nodes SET collapsed=1 WHERE id=?1", [group])?;
            }
            let selected = ids.iter().take(1024).copied().collect::<Vec<_>>();
            let target = match name {
                "nodes-1024" => BoardFitTarget::Nodes(selected),
                "all-except-1024" => BoardFitTarget::AllExcept(selected),
                _ => BoardFitTarget::All,
            };
            for _ in 0..8 {
                std::hint::black_box(store.board_visible_extent(board, 0, &target)?);
            }
            let started = Instant::now();
            let mut samples = Vec::new();
            while samples.len() < 2000 && (samples.len() < 128 || started.elapsed().as_secs_f64() < 1.0) {
                let tick = Instant::now();
                let extent = store.board_visible_extent(board, 0, &target)?;
                assert!(extent.bounds.is_some());
                if name == "nodes-1024" {
                    let selected_count = count.min(1024);
                    let expected = f64::from(u32::try_from(selected_count - 1)?) * 340.0 + 320.0;
                    assert_eq!(
                        extent.bounds.ok_or("missing explicit target")?.max_x.to_bits(),
                        expected.to_bits()
                    );
                }
                if name == "collapsed-children" {
                    assert_eq!(
                        extent.bounds.ok_or("missing group")?.max_x.to_bits(),
                        10.0_f64.to_bits()
                    );
                }
                std::hint::black_box(extent);
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{name}-{count}"),"nodeCount":count+1,"targetIdCount":target_ids(&target).len(),"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":8}));
        }
    }
    let source_files = [
        "crates/catalog-store/src/board_visible_extent.rs",
        "crates/catalog-store/src/board_visible_extent/bench.rs",
        "crates/catalog-store/src/board_spatial.rs",
        "crates/catalog-store/src/board_documents.rs",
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
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"board-visible-fit","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"warmed in-memory SQLite production visible extent queries; one parent group, 1k/10k/50k notes, compact include/exclude targets and worst-case collapsed extremal descendants; excludes deep hierarchy, source joins, disk, IPC, pixels, GPU and frame latency","baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
