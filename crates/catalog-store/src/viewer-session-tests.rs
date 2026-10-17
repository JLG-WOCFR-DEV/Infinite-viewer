use super::*;
use crate::{BoardCommand, BoardNodeMutation, BoardTransform, CanvasRect, CatalogStoreConfig};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn create(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let board = Uuid::new_v4();
    store.create_board_document(board, "Session", 1)?;
    Ok(board)
}
fn apply(store: &mut CatalogStore, board: Uuid, command: &BoardCommand) -> Result<(), CatalogError> {
    store.apply_board_operation(
        board,
        store.board_document(board)?.revision,
        Uuid::new_v4(),
        command,
        2,
    )?;
    Ok(())
}
fn note(store: &mut CatalogStore, board: Uuid) -> Result<BoardNodeId, CatalogError> {
    let id = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id,
                parent: None,
                text: "Synthetic".into(),
                transform: BoardTransform {
                    rect: CanvasRect::new(1.0, 2.0, 30.0, 40.0)?,
                    rotation_degrees: 0.0,
                    crop: None,
                },
            }],
        },
    )?;
    Ok(id)
}
fn checkpoint(store: &mut CatalogStore, board: Uuid) -> Result<ViewerSessionCheckpoint, CatalogError> {
    let document = store.board_document(board)?;
    Ok(ViewerSessionCheckpoint {
        generation: store.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Board {
            id: board,
            selection: BoardSelectionToken::all(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            camera_mode: ViewerSessionCameraMode::Document,
            expected_revision: document.revision,
            camera: BoardCamera::new(900_000_000.125, -800_000_000.375, -5.25)?,
        }),
        saved_at_ms: 10,
    })
}
fn ready(store: &mut CatalogStore) -> Result<ViewerSessionRestore, Box<dyn std::error::Error>> {
    match store.read_viewer_session()? {
        ViewerSessionRead::Ready(ready) => Ok(ready),
        other => Err(format!("unexpected state: {other:?}").into()),
    }
}
fn restored_board(
    store: &mut CatalogStore,
) -> Result<ViewerSessionRestoredBoard, Box<dyn std::error::Error>> {
    match ready(store)?.destination {
        ViewerSessionRestoredDestination::Board(board) => Ok(*board),
        _ => Err("missing restored board".into()),
    }
}
fn stored_bytes(store: &CatalogStore) -> Result<(String, Vec<u8>, Vec<u8>), CatalogError> {
    Ok(store.connection.query_row(
        "SELECT destination,request_hash,checksum FROM viewer_session",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?)
}

#[test]
fn migration_preserves_legacy_absence_document_history_and_reserved_generations() -> TestResult {
    for fts in [false, true] {
        let dir = tempfile::tempdir()?;
        let config = CatalogStoreConfig {
            database_path: dir.path().join("session.sqlite3"),
            enable_wal: true,
            enable_fts5: fts,
        };
        let mut store = CatalogStore::open(&config)?;
        let board = create(&mut store)?;
        note(&mut store, board)?;
        let document = store.board_document(board)?;
        let history = store.board_history_status(board)?;
        // Remove only the additive v28 state to reproduce a schema-27 catalogue.
        store.connection.execute_batch("DROP TABLE viewer_session; DROP TABLE viewer_session_clock; DELETE FROM schema_migrations WHERE version=28")?;
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
        assert_eq!(store.board_document(board)?, document);
        assert_eq!(store.board_history_status(board)?, history);
        assert_eq!(store.reserve_viewer_session_generation()?, 1);
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert_eq!(store.reserve_viewer_session_generation()?, 2);
        assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
        store.quick_check()?;
    }
    Ok(())
}

#[test]
fn reservations_can_commit_in_order_but_superseded_checkpoint_never_changes_camera() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let first = checkpoint(&mut store, board)?;
    let mut second = ViewerSessionCheckpoint {
        generation: store.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Sources,
        board: None,
        saved_at_ms: 11,
    };
    store.checkpoint_viewer_session(&first)?;
    store.checkpoint_viewer_session(&second)?;
    let document = store.board_document(board)?;
    let stored = stored_bytes(&store)?;
    assert!(matches!(
        store.checkpoint_viewer_session(&first),
        Err(CatalogError::ViewerSessionSuperseded)
    ));
    assert_eq!(store.board_document(board)?, document);
    assert_eq!(stored_bytes(&store)?, stored);
    assert!(matches!(
        ready(&mut store)?.destination,
        ViewerSessionRestoredDestination::Sources
    ));
    second.generation = store.reserve_viewer_session_generation()?;
    second.destination = ViewerSessionDestination::None;
    store.checkpoint_viewer_session(&second)?;
    assert!(matches!(
        ready(&mut store)?.destination,
        ViewerSessionRestoredDestination::None
    ));
    Ok(())
}

#[test]
fn replay_proves_original_commit_after_active_and_document_deletion() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let active = note(&mut store, board)?;
    let mut request = checkpoint(&mut store, board)?;
    if let ViewerSessionDestination::Board { active: value, .. } = &mut request.destination {
        *value = Some(active);
    }
    let first = store.checkpoint_viewer_session(&request)?;
    assert!(first.camera_revision.is_some());
    assert!(
        store
            .checkpoint_viewer_session(&request)?
            .camera_revision
            .is_some()
    );
    let original = stored_bytes(&store)?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: active }],
        },
    )?;
    let replay = store.checkpoint_viewer_session(&request)?;
    assert!(replay.replayed && replay.camera_revision.is_none());
    assert_eq!(replay.committed_revision, first.committed_revision);
    let restored = restored_board(&mut store)?;
    assert_eq!(
        restored.document.revision,
        replay.current_revision.ok_or("no current revision")?
    );
    assert_eq!(restored.selection.snapshot.count, 0);
    assert!(restored.selection.active.is_none());
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert!(store.checkpoint_viewer_session(&request)?.replayed);
    assert!(matches!(
        store.read_viewer_session()?,
        ViewerSessionRead::BoardUnavailable { .. }
    ));
    store
        .connection
        .execute("DELETE FROM boards WHERE id=?1", [board])?;
    let replay = store.checkpoint_viewer_session(&request)?;
    assert!(replay.replayed && replay.current_revision.is_none() && replay.camera_revision.is_none());
    assert_eq!(stored_bytes(&store)?, original);
    Ok(())
}

#[test]
fn unchanged_camera_changes_only_session_and_preserves_redo() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Changed".into(),
        },
    )?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let history = store.board_history_status(board)?;
    let original = store.board_document(board)?;
    let mut request = checkpoint(&mut store, board)?;
    request.board.as_mut().ok_or("board")?.camera = original.camera;
    let receipt = store.checkpoint_viewer_session(&request)?;
    assert_eq!(receipt.committed_revision, Some(original.revision));
    assert!(receipt.camera_revision.is_none());
    assert_eq!(store.board_document(board)?, original);
    assert_eq!(store.board_history_status(board)?, history);
    let mut changed = request.clone();
    changed.saved_at_ms += 1;
    assert!(matches!(
        store.checkpoint_viewer_session(&changed),
        Err(CatalogError::ViewerSessionConflict)
    ));
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_document(board)?.name, "Changed");
    assert!(
        store
            .checkpoint_viewer_session(&request)?
            .camera_revision
            .is_none()
    );
    Ok(())
}

#[test]
fn current_revision_restoration_is_read_only_and_all_selects_new_occurrences() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    let original = stored_bytes(&store)?;
    note(&mut store, board)?;
    let changes = store.connection.total_changes();
    for _ in 0..3 {
        let restored = restored_board(&mut store)?;
        assert_eq!(restored.selection.snapshot.count, 2);
        assert_eq!(restored.document.revision, store.board_document(board)?.revision);
        assert_eq!(stored_bytes(&store)?, original);
    }
    assert_eq!(store.connection.total_changes(), changes);
    Ok(())
}

#[test]
fn checkpoint_rollback_keeps_camera_session_history_receipts_and_reservation() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    let first = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&first)?;
    let mut pending = checkpoint(&mut store, board)?;
    pending.board.as_mut().ok_or("board")?.camera.x = 100.5;
    let document = store.board_document(board)?;
    let history = store.board_history_status(board)?;
    let stored = stored_bytes(&store)?;
    for stage in [
        CheckpointStep::BeforeMutation,
        CheckpointStep::CameraWritten,
        CheckpointStep::SessionWritten,
    ] {
        assert!(
            store
                .checkpoint_viewer_session_with_hook(&pending, &mut |actual| if actual == stage {
                    Err(CatalogError::InvalidViewerSession)
                } else {
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(store.board_document(board)?, document);
        assert_eq!(store.board_history_status(board)?, history);
        assert_eq!(stored_bytes(&store)?, stored);
        assert_eq!(ready(&mut store)?.generation, first.generation);
    }
    store.checkpoint_viewer_session(&pending)?;
    assert_eq!(ready(&mut store)?.generation, pending.generation);
    Ok(())
}

#[test]
fn checkpoints_never_evict_any_of_the_512_document_receipts() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let oldest = Uuid::new_v4();
    for index in 0..512 {
        store.apply_board_operation(
            board,
            index,
            if index == 0 { oldest } else { Uuid::new_v4() },
            &BoardCommand::Rename {
                name: format!("Name {index}"),
            },
            2,
        )?;
    }
    let history = store.board_history_status(board)?;
    for index in 0..520 {
        let mut request = checkpoint(&mut store, board)?;
        request.board.as_mut().ok_or("board")?.camera.x = f64::from(index);
        store.checkpoint_viewer_session(&request)?;
    }
    let replay = store.apply_board_operation(
        board,
        0,
        oldest,
        &BoardCommand::Rename {
            name: "Name 0".into(),
        },
        2,
    )?;
    assert!(replay.replayed);
    assert_eq!(store.board_document(board)?.name, "Name 511");
    let after = store.board_history_status(board)?;
    assert_eq!(
        (after.undo_count, after.redo_count),
        (history.undo_count, history.redo_count)
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM board_operation_receipts WHERE board_id=?1",
            [board],
            |r| r.get::<_, i64>(0)
        )?,
        512
    );
    Ok(())
}

#[test]
fn corruption_and_unknown_format_are_distinct_from_legacy_and_sql_failure() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    store
        .connection
        .execute("UPDATE viewer_session SET format=2", [])?;
    assert!(matches!(
        store.read_viewer_session()?,
        ViewerSessionRead::UnknownFormat(2)
    ));
    assert!(store.reserve_viewer_session_generation().is_err());
    assert!(store.checkpoint_viewer_session(&request).is_err());
    store
        .connection
        .execute("UPDATE viewer_session SET format=1,destination='{}'", [])?;
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
    assert_eq!(stored_bytes(&store)?.0, "{}");
    store.connection.execute("DELETE FROM viewer_session_clock", [])?;
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
    assert!(store.reserve_viewer_session_generation().is_err());
    store.connection.execute("DROP TABLE viewer_session_clock", [])?;
    assert!(store.read_viewer_session().is_err());
    Ok(())
}

#[test]
fn invalid_unreserved_and_exhausted_generations_never_wrap_or_write() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let mut request = checkpoint(&mut store, board)?;
    for generation in [0, 2, u64::MAX] {
        request.generation = generation;
        assert!(store.checkpoint_viewer_session(&request).is_err());
        assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
    }
    store
        .connection
        .execute("UPDATE viewer_session_clock SET generation=?1", [i64::MAX])?;
    assert!(matches!(
        store.reserve_viewer_session_generation(),
        Err(CatalogError::ViewerSessionGenerationExhausted)
    ));
    assert_eq!(
        store
            .connection
            .query_row("SELECT generation FROM viewer_session_clock", [], |r| r
                .get::<_, i64>(0))?,
        i64::MAX
    );
    Ok(())
}

#[path = "viewer-session-bench.rs"]
mod bench;
#[path = "viewer-session-cache-tests.rs"]
mod cache;
#[path = "viewer-session-phase-probe.rs"]
pub mod phase_probe;
#[path = "viewer-session-recovery-tests.rs"]
mod recovery;
#[path = "viewer-session-validation-tests.rs"]
mod validation;
#[path = "viewer-session-view-tests.rs"]
mod view;
