//! Real owned child termination at transaction boundaries; no native UI or user catalogue.
use super::*;
use std::{
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn stop(child: &mut OwnedChild, barrier: &Path) -> TestResult {
    let start = Instant::now();
    while !barrier.is_file() {
        if child.0.try_wait()?.is_some() {
            return Err("owned session child exited before barrier".into());
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("session child barrier timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.0.kill()?;
    assert!(!child.0.wait()?.success());
    Ok(())
}
fn state(store: &CatalogStore) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let mut hash = Sha256::new();
    for (table, order) in [
        ("boards", "id"),
        ("board_nodes", "id"),
        ("board_node_sources", "node_id"),
        ("board_history", "board_id,sequence"),
        ("board_history_state", "board_id"),
        ("board_operation_receipts", "operation_id"),
        ("viewer_session", "singleton"),
        ("viewer_session_clock", "singleton"),
    ] {
        hash.update(table.as_bytes());
        let mut statement = store
            .connection
            .prepare(&format!("SELECT * FROM {table} ORDER BY {order}"))?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            hash.update([0xff]);
            for column in 0..columns {
                let bytes = format!("{:?}", row.get_ref(column)?);
                hash.update(u64::try_from(bytes.len())?.to_le_bytes());
                hash.update(bytes.as_bytes());
            }
        }
    }
    Ok(hash.finalize().into())
}
fn pending(
    board: Uuid,
    generation: u64,
    revision: u64,
    camera_mode: ViewerSessionCameraMode,
) -> Result<ViewerSessionCheckpoint, CatalogError> {
    Ok(ViewerSessionCheckpoint {
        generation,
        destination: ViewerSessionDestination::Board {
            id: board,
            selection: BoardSelectionToken::all(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            camera_mode,
            expected_revision: revision,
            camera: BoardCamera::new(-700_000_000.625, 600_000_000.875, 4.5)?,
        }),
        saved_at_ms: 20,
    })
}
#[test]
#[ignore = "owned child for real session crash-boundary tests"]
fn session_crash_child() -> TestResult {
    let path = std::env::var_os("IV_SESSION_DATABASE").ok_or("missing database")?;
    let barrier = std::env::var_os("IV_SESSION_BARRIER").ok_or("missing barrier")?;
    let stage = std::env::var("IV_SESSION_STAGE")?;
    let owner = crate::CatalogLease::acquire(Path::new(&path))?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
        owner.database_path().to_owned(),
    ))?;
    let board = Uuid::parse_str(&std::env::var("IV_SESSION_BOARD")?)?;
    let revision = std::env::var("IV_SESSION_REVISION")?.parse()?;
    let camera_mode = match std::env::var("IV_SESSION_CAMERA_MODE")?.as_str() {
        "document" => ViewerSessionCameraMode::Document,
        "view" => ViewerSessionCameraMode::View,
        _ => return Err("bad camera mode".into()),
    };
    let generation = store.reserve_viewer_session_generation()?;
    let target = match stage.as_str() {
        "reserved" => None,
        "before" => Some(CheckpointStep::BeforeMutation),
        "camera" => Some(CheckpointStep::CameraWritten),
        "session" => Some(CheckpointStep::SessionWritten),
        "committed" => Some(CheckpointStep::Committed),
        _ => return Err("bad stage".into()),
    };
    let pause = || -> Result<(), CatalogError> {
        std::fs::write(&barrier, b"session reached").map_err(CatalogError::Io)?;
        loop {
            std::thread::park_timeout(Duration::from_millis(100));
        }
    };
    if target.is_none() {
        pause()?;
    }
    store.checkpoint_viewer_session_with_hook(
        &pending(board, generation, revision, camera_mode)?,
        &mut |actual| {
            if Some(actual) == target { pause() } else { Ok(()) }
        },
    )?;
    Err("child escaped barrier".into())
}
fn crash(stage: &str) -> TestResult {
    crash_with_mode(stage, ViewerSessionCameraMode::Document)
}
fn crash_with_mode(stage: &str, camera_mode: ViewerSessionCameraMode) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.sqlite3");
    let barrier = dir.path().join("barrier");
    let config = CatalogStoreConfig::local_default(path.clone());
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Redo survives".into(),
        },
    )?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let first = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&first)?;
    let revision = store.board_document(board)?.revision;
    // Calculate the complete expected pre-commit state, including the child's reservation.
    let expected_generation = store.reserve_viewer_session_generation()?;
    let before = state(&store)?;
    store
        .connection
        .execute("UPDATE viewer_session_clock SET generation=generation-1", [])?;
    drop(store);
    let mut child = OwnedChild(
        Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "viewer_session::tests::recovery::session_crash_child",
                "--nocapture",
            ])
            .env("IV_SESSION_DATABASE", &path)
            .env("IV_SESSION_BARRIER", &barrier)
            .env("IV_SESSION_STAGE", stage)
            .env("IV_SESSION_BOARD", board.to_string())
            .env("IV_SESSION_REVISION", revision.to_string())
            .env(
                "IV_SESSION_CAMERA_MODE",
                if camera_mode == ViewerSessionCameraMode::View {
                    "view"
                } else {
                    "document"
                },
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    stop(&mut child, &barrier)?;
    let owner = crate::CatalogLease::acquire(&path)?;
    let mut store = CatalogStore::open(&config)?;
    let request = pending(board, expected_generation, revision, camera_mode)?;
    if stage == "committed" {
        assert_ne!(state(&store)?, before);
        assert_eq!(ready(&mut store)?.generation, expected_generation);
        assert_eq!(
            store.board_document(board)?.camera,
            request.board.ok_or("board")?.camera
        );
    } else {
        assert_eq!(state(&store)?, before);
        assert_eq!(ready(&mut store)?.generation, first.generation);
    }
    let snapshot = state(&store)?;
    let receipt = store.checkpoint_viewer_session(&request)?;
    assert_eq!(receipt.replayed, stage == "committed");
    if receipt.replayed {
        assert_eq!(state(&store)?, snapshot);
    }
    assert!(store.checkpoint_viewer_session(&request)?.replayed);
    assert_eq!(
        store.board_document(board)?.revision,
        revision + u64::from(camera_mode == ViewerSessionCameraMode::Document)
    );
    assert_eq!(
        receipt.camera_revision.is_some(),
        camera_mode == ViewerSessionCameraMode::Document
    );
    assert_eq!(
        store.reserve_viewer_session_generation()?,
        expected_generation + 1
    );
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_document(board)?.name, "Redo survives");
    assert_eq!(
        store.board_document(board)?.camera,
        request.board.ok_or("board")?.camera
    );
    store.quick_check()?;
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r
                .get::<_, i64>(0))?,
        0
    );
    drop(store);
    drop(owner);
    Ok(())
}
#[test]
fn crash_after_reservation_preserves_previous_destination() -> TestResult {
    crash("reserved")
}
#[test]
fn crash_before_camera_preserves_previous_checkpoint() -> TestResult {
    crash("before")
}
#[test]
fn crash_between_camera_and_session_rolls_back_both() -> TestResult {
    crash("camera")
}
#[test]
fn crash_after_session_before_commit_rolls_back_both() -> TestResult {
    crash("session")
}
#[test]
fn crash_after_commit_without_reply_restores_committed_checkpoint() -> TestResult {
    crash("committed")
}

#[test]
fn view_crash_boundaries_preserve_content_revision_and_atomic_destination() -> TestResult {
    for stage in ["reserved", "before", "camera", "session", "committed"] {
        crash_with_mode(stage, ViewerSessionCameraMode::View)?;
    }
    Ok(())
}
