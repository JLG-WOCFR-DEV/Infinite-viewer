use super::*;
use crate::{BoardCommand, CatalogStoreConfig};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

fn populate(store: &mut CatalogStore, count: u32) -> Result<Uuid, CatalogError> {
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Synthetic marquee".into(),
        },
        1,
    )?;
    // Setup uses the production schema and spatial triggers, outside the measured region.
    let tx = store.connection.transaction()?;
    {
        let mut insert = tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,?4,10,10,?5,'{\"text\":\"Synthetic\"}',1)")?;
        for index in 0..count {
            insert.execute(params![
                Uuid::from_u128(u128::from(index) + 1),
                board,
                f64::from(index % 200) * 20.0,
                f64::from(index / 200) * 20.0,
                index
            ])?;
        }
    }
    tx.commit()?;
    Ok(board)
}

#[test]
#[ignore = "optimized marquee benchmark; explicit build provenance and output required"]
fn optimized_board_marquee_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_MARQUEE_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let evidence: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var(
        "INFINITE_VIEWER_MARQUEE_BUILD_EVIDENCE",
    )?)?)?;
    let git_sha = evidence["gitSha"].as_str().ok_or("build SHA required")?;
    let binary_sha = format!("{:x}", Sha256::digest(std::fs::read(std::env::current_exe()?)?));
    if evidence["passed"] != true
        || evidence["gitDirty"] != false
        || evidence["testBinarySha256"].as_str() != Some(binary_sha.as_str())
        || machine.is_empty()
        || output.exists()
        || !output.starts_with(workspace.join("artifacts"))
    {
        return Err("invalid benchmark provenance or output".into());
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success()
        || String::from_utf8(git.stdout)?.trim() != git_sha
        || !status.status.success()
        || !status.stdout.is_empty()
    {
        return Err("checkout does not match the clean build".into());
    }
    let campaign = Instant::now();
    let mut scenarios = Vec::new();
    for count in [1000_u32, 10_000, 50_000, 100_000] {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
            directory.path().join("catalog.sqlite3"),
        ))?;
        let board = populate(&mut store, count)?;
        store.quick_check()?;
        let full = BoardSpatialBounds {
            min_x: -1.0,
            max_x: 4000.0,
            min_y: -1.0,
            max_y: f64::from(count / 200) * 20.0,
        };
        let half = BoardSpatialBounds {
            max_x: 1990.0,
            ..full
        };
        let one = BoardSpatialBounds {
            max_x: 11.0,
            max_y: 11.0,
            ..full
        };
        let empty = BoardSpatialBounds {
            min_x: -100.0,
            max_x: -90.0,
            min_y: -100.0,
            max_y: -90.0,
        };
        let cases = [
            ("replace-one", one, BoardMarqueeMode::Replace, false, 1),
            ("replace-half", half, BoardMarqueeMode::Replace, false, count / 2),
            ("replace-all", full, BoardMarqueeMode::Replace, false, count),
            ("replace-empty", empty, BoardMarqueeMode::Replace, false, 0),
            ("add-half-to-all", half, BoardMarqueeMode::Add, true, count),
            (
                "toggle-half-of-all",
                half,
                BoardMarqueeMode::Toggle,
                true,
                count / 2,
            ),
        ];
        let changes = store.connection.total_changes();
        for (name, region, mode, all, expected) in cases {
            let base = if all {
                BoardSelectionToken::all()
            } else {
                BoardSelectionToken::default()
            };
            for _ in 0..8 {
                let result = store.board_marquee_selection(board, 0, region, &base, mode)?;
                assert_eq!(result.snapshot.count, usize::try_from(expected)?);
            }
            let begin = Instant::now();
            let mut samples = Vec::with_capacity(128);
            for _ in 0..128 {
                let tick = Instant::now();
                let result = store.board_marquee_selection(board, 0, region, &base, mode)?;
                let elapsed = tick.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(result.snapshot.count, usize::try_from(expected)?);
                std::hint::black_box(result);
                samples.push(elapsed);
            }
            let duration_ms = begin.elapsed().as_secs_f64() * 1000.0;
            let mut ordered = samples.clone();
            ordered.sort_by(f64::total_cmp);
            let percentile = |q: usize| ordered[(ordered.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({
                "name": name, "nodeCount": count, "expectedSelectionCount": expected,
                "p50Ms": percentile(50), "p95Ms": percentile(95), "p99Ms": percentile(99),
                "maxMs": ordered.last(), "sampleCount": samples.len(), "warmupCount": 8,
                "durationMs": duration_ms, "samplesMs": samples
            }));
        }
        assert_eq!(store.connection.total_changes(), changes);
        assert_eq!(store.board_document(board)?.revision, 0);
        store.quick_check()?;
    }
    let report = serde_json::json!({
        "schemaVersion": 1, "benchmark": "board-marquee-catalog", "releaseBuild": true,
        "gitSha": git_sha, "gitDirty": false, "binarySha256": binary_sha,
        "machine": machine, "hostWorkloadsControlled": false,
        "durationMs": campaign.elapsed().as_secs_f64() * 1000.0,
        "generatedAtUnixMs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "scope": "Production rectangle selection in warmed file-backed SQLite; exact geometry and token projection. Synthetic ungrouped notes, fixed IDs and grid. Excludes fixture creation, IPC, GPU, pointer frames and cold disk.",
        "qualification": "New operation with no previous implementation to compare. Existing budgets unchanged. Native gesture and controlled-load qualification remain separate.",
        "scenarios": scenarios
    });
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
