//! Test-only attribution of actual selection statements and session transaction phases.
use super::*;
use rusqlite::{Statement, StatementStatus};
use std::{cell::RefCell, path::PathBuf, time::Instant};
thread_local! { static WORK:RefCell<Option<SqlWork>>=const {RefCell::new(None)}; }
#[derive(Default, serde::Serialize)]
pub struct SqlWork {
    runs: i32,
    vm_steps: i32,
    full_scan_steps: i32,
    pub decoded_sessions: usize,
}
pub fn record_session_decode() {
    WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            work.decoded_sessions += 1;
        }
    });
}
pub fn record_statement(statement: &Statement<'_>) {
    WORK.with_borrow_mut(|work| {
        if let Some(work) = work {
            work.runs += statement.get_status(StatementStatus::Run);
            work.vm_steps += statement.get_status(StatementStatus::VmStep);
            work.full_scan_steps += statement.get_status(StatementStatus::FullscanStep);
        }
    });
}
struct Recording;
impl Drop for Recording {
    fn drop(&mut self) {
        WORK.with_borrow_mut(|w| *w = None);
    }
}
pub fn capture<T>(action: impl FnOnce() -> Result<T, CatalogError>) -> Result<(T, SqlWork), CatalogError> {
    WORK.with_borrow_mut(|w| *w = Some(SqlWork::default()));
    let _guard = Recording;
    let value = action()?;
    let work = WORK
        .with_borrow_mut(Option::take)
        .ok_or(CatalogError::InvalidViewerSession)?;
    Ok((value, work))
}
#[test]
fn unchanged_session_is_not_decoded_again_for_reservation_or_replay() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    let (_, work) = capture(|| {
        store.reserve_viewer_session_generation()?;
        store.checkpoint_viewer_session(&request)?;
        store.read_viewer_session()
    })?;
    assert_eq!(
        work.decoded_sessions, 0,
        "identical committed bytes were already validated"
    );
    Ok(())
}
fn fixture(store: &mut CatalogStore, count: u32) -> Result<(Uuid, BoardSelectionToken), CatalogError> {
    let board = create(store)?;
    let mut explicit = BoardSelectionToken::default();
    let tx = store.connection.transaction()?;
    {
        let mut statement=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,'note',?3,0,10,10,'{\"text\":\"Synthetic\"}',1)")?;
        for index in 1..=count {
            let id = BoardNodeId::new(Uuid::from_u128(u128::from(index)))?;
            statement.execute(params![id.uuid(), board, f64::from(index)])?;
            explicit.point(Some(id), true)?;
        }
    }
    tx.commit()?;
    Ok((board, explicit))
}
#[test]
fn dense_explicit_selection_does_not_execute_one_sql_statement_per_occurrence() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, predicate) = fixture(&mut store, 8192)?;
    let (snapshot, work) = capture(|| store.board_selection_snapshot(board, 0, &predicate))?;
    assert_eq!(snapshot.count, 8192);
    assert!(
        work.runs <= 8,
        "dense selection executes {} SQL statements ({} VM steps)",
        work.runs,
        work.vm_steps
    );
    Ok(())
}
#[test]
fn sparse_selection_keeps_indexed_access_on_a_large_document() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, _) = fixture(&mut store, 8192)?;
    let mut predicate = BoardSelectionToken::default();
    predicate.point(Some(BoardNodeId::new(Uuid::from_u128(1))?), false)?;
    let (snapshot, work) = capture(|| store.board_selection_snapshot(board, 0, &predicate))?;
    assert_eq!(snapshot.count, 1);
    assert!(
        work.full_scan_steps < 64 && work.vm_steps < 256,
        "sparse selection must stay independent of document size"
    );
    Ok(())
}
#[test]
fn large_sparse_selection_bounds_its_density_probe() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, _) = fixture(&mut store, 32_768)?;
    let mut predicate = BoardSelectionToken::default();
    for index in 1..=4096_u128 {
        predicate.point(Some(BoardNodeId::new(Uuid::from_u128(index))?), true)?;
    }
    let (snapshot, work) = capture(|| store.board_selection_snapshot(board, 0, &predicate))?;
    assert_eq!(snapshot.count, 4096);
    assert_eq!(work.runs, 4097, "bounded density probe plus indexed occurrences");
    assert!(
        work.vm_steps < 200_000,
        "work must follow selection size, not document size"
    );
    Ok(())
}
#[test]
fn dense_walk_preserves_visibility_tombstones_and_strict_foreign_validation() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, mut predicate) = fixture(&mut store, 8192)?;
    let group = Uuid::from_u128(8193);
    store.connection.execute(
        "INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,collapsed,updated_at) VALUES (?1,?2,'group',0,0,10,10,'{}',1,1)",
        params![group,board],
    )?;
    store.connection.execute(
        "UPDATE board_nodes SET parent_id=?1 WHERE id=?2",
        params![group, Uuid::from_u128(1)],
    )?;
    store.connection.execute(
        "UPDATE board_nodes SET present=0 WHERE id=?1",
        [Uuid::from_u128(8192)],
    )?;
    let before = predicate.clone();
    let (snapshot, work) = capture(|| store.board_selection_snapshot(board, 0, &predicate))?;
    assert!(work.runs <= 8);
    assert_eq!(snapshot.count, 8190);
    assert_eq!(predicate, before);
    let bounds = snapshot.bounds.ok_or("missing selected bounds")?;
    assert_eq!((bounds.min_x, bounds.max_x), (2.0, 8201.0));
    let foreign = create(&mut store)?;
    let outside = BoardNodeId::new(Uuid::from_u128(8194))?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,'note',0,0,10,10,'{\"text\":\"Foreign\"}',1)",params![outside.uuid(),foreign])?;
    predicate.point(Some(outside), true)?;
    assert!(store.board_selection_snapshot(board, 0, &predicate).is_err());
    predicate.point(Some(outside), true)?;
    predicate.point(Some(BoardNodeId::new(Uuid::from_u128(8195))?), true)?;
    assert!(store.board_selection_snapshot(board, 0, &predicate).is_err());
    store
        .connection
        .execute("UPDATE board_nodes SET collapsed=0 WHERE id=?1", [group])?;
    store.connection.execute(
        "UPDATE board_nodes SET present=1 WHERE id=?1",
        [Uuid::from_u128(8192)],
    )?;
    assert_eq!(store.board_selection_snapshot(board, 0, &before)?.count, 8192);
    Ok(())
}
fn stats(name: &str, samples: &[f64]) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let p = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":samples.iter().sum::<f64>(),"samplesMs":samples,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":sorted.last()})
}
#[test]
#[ignore = "optimized session phase attribution; explicit output and machine required"]
fn optimized_session_phase_report() -> TestResult {
    if cfg!(debug_assertions) {
        return Err("release required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_PHASE_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let dir = tempfile::tempdir()?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
        dir.path().join("phase.sqlite3"),
    ))?;
    let (board, predicate) = fixture(&mut store, 100_000)?;
    let mut request = checkpoint(&mut store, board)?;
    request.destination = ViewerSessionDestination::Board {
        id: board,
        selection: predicate,
        active: None,
    };
    store.checkpoint_viewer_session(&request)?;
    let mut samples: [Vec<f64>; 5] = std::array::from_fn(|_| Vec::new());
    let mut sql = Vec::new();
    for index in 0..32 {
        let start = Instant::now();
        request.generation = store.reserve_viewer_session_generation()?;
        samples[0].push(start.elapsed().as_secs_f64() * 1000.0);
        let document = store.board_document(board)?;
        request.board = Some(ViewerSessionBoardCheckpoint {
            camera_mode: ViewerSessionCameraMode::Document,
            expected_revision: document.revision,
            camera: BoardCamera::new(f64::from(index), document.camera.y, document.camera.log2_zoom)?,
        });
        let mut tick = Instant::now();
        let (_, work) = capture(|| {
            store.checkpoint_viewer_session_with_hook(&request, &mut |step| {
                let elapsed = tick.elapsed().as_secs_f64() * 1000.0;
                tick = Instant::now();
                let slot = match step {
                    CheckpointStep::BeforeMutation => 1,
                    CheckpointStep::CameraWritten => 2,
                    CheckpointStep::SessionWritten => 3,
                    CheckpointStep::Committed => 4,
                };
                samples[slot].push(elapsed);
                Ok(())
            })
        })?;
        sql.push(work);
    }
    let names = [
        "reserve",
        "validate-envelope-and-prior-receipt",
        "validate-selection-and-write-camera",
        "write-session-and-checksum",
        "commit-and-receipt",
    ];
    let phases: Vec<_> = names
        .into_iter()
        .zip(&samples)
        .map(|(n, s)| stats(n, s))
        .collect();
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() || !dirty.status.success() {
        return Err("missing git provenance".into());
    }
    let files = [
        "crates/catalog-store/src/viewer_session.rs",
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
        "crates/catalog-store/src/board_selection.rs",
        "crates/catalog-store/src/viewer_session/tests/phase_probe.rs",
        "Cargo.lock",
    ];
    let mut hash = Sha256::new();
    for file in files {
        hash.update(file.as_bytes());
        hash.update(std::fs::read(root.join(file))?);
    }
    let report = serde_json::json!({"releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,"sourceFiles":files,"sourceFingerprint":format!("{:x}",hash.finalize()),"phases":phases,"selectionSql":sql,"hostWorkloadsControlled":false,"existingBudgetChanged":false,"scope":"Actual catalogue calls; test-only hook attribution adds observer overhead. Final phase includes commit, receipt and validation cache population. 100k explicit identities, local WAL, no renderer/IPC. No budget qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
