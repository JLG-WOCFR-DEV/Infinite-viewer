//! Automatic view persistence has its own identity, but never advances the content revision.
use super::*;

fn view(store: &mut CatalogStore, board: Uuid) -> Result<ViewerSessionCheckpoint, CatalogError> {
    let mut request = checkpoint(store, board)?;
    request
        .board
        .as_mut()
        .ok_or(CatalogError::InvalidViewerSession)?
        .camera_mode = ViewerSessionCameraMode::View;
    Ok(request)
}

#[test]
fn view_preserves_a_prepared_content_command_revision_history_and_timestamp() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Redo target".into(),
        },
    )?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let before = store.board_document(board)?;
    let history = store.board_history_status(board)?;
    let prepared_operation = Uuid::new_v4();
    let prepared_revision = before.revision;
    let request = view(&mut store, board)?;
    let receipt = store.checkpoint_viewer_session(&request)?;
    assert_eq!(receipt.committed_revision, Some(prepared_revision));
    assert_eq!(receipt.current_revision, Some(prepared_revision));
    assert!(receipt.camera_revision.is_none());
    let expected = BoardDocument {
        camera: request.board.ok_or("board")?.camera,
        ..before
    };
    assert_eq!(store.board_document(board)?, expected);
    assert_eq!(store.board_history_status(board)?, history);
    // This command was captured before the automatic camera write. Keep its original UUID and R.
    let applied = store.apply_board_operation(
        board,
        prepared_revision,
        prepared_operation,
        &BoardCommand::Redo,
        30,
    )?;
    assert!(!applied.replayed);
    assert_eq!(store.board_document(board)?.name, "Redo target");
    assert_eq!(store.board_document(board)?.camera, expected.camera);
    let replay = store.checkpoint_viewer_session(&request)?;
    assert!(replay.replayed && replay.camera_revision.is_none());
    assert_eq!(replay.committed_revision, Some(prepared_revision));
    assert_eq!(replay.current_revision, Some(prepared_revision + 1));
    Ok(())
}

#[test]
fn mode_is_part_of_retry_identity_even_when_the_camera_is_unchanged() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let mut request = checkpoint(&mut store, board)?;
    request.board.as_mut().ok_or("board")?.camera = store.board_document(board)?.camera;
    // Existing document envelope bytes retain their original shape and hash.
    let encoded = serde_json::to_value(&request)?;
    assert_eq!(encoded["board"].as_object().ok_or("object")?.len(), 2);
    assert!(encoded["board"].get("camera_mode").is_none());
    store.checkpoint_viewer_session(&request)?;
    let original = stored_bytes(&store)?;
    let mut changed = request.clone();
    changed.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::View;
    assert_eq!(serde_json::to_value(&changed)?["board"]["camera_mode"], "view");
    assert!(matches!(
        store.checkpoint_viewer_session(&changed),
        Err(CatalogError::ViewerSessionConflict)
    ));
    assert_eq!(stored_bytes(&store)?, original);
    assert!(store.checkpoint_viewer_session(&request)?.replayed);
    changed.generation = store.reserve_viewer_session_generation()?;
    store.checkpoint_viewer_session(&changed)?;
    let mut wrong_mode = changed.clone();
    wrong_mode.board.as_mut().ok_or("board")?.camera_mode = ViewerSessionCameraMode::Document;
    assert!(matches!(
        store.checkpoint_viewer_session(&wrong_mode),
        Err(CatalogError::ViewerSessionConflict)
    ));
    assert!(store.checkpoint_viewer_session(&changed)?.replayed);
    Ok(())
}

#[test]
fn newer_view_at_the_same_revision_wins_by_generation_and_old_replay_cannot_rewind_it() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let active = note(&mut store, board)?;
    let revision = store.board_document(board)?.revision;
    let first = view(&mut store, board)?;
    store.checkpoint_viewer_session(&first)?;
    let mut next = view(&mut store, board)?;
    next.board.as_mut().ok_or("board")?.camera.x += 1.0;
    next.destination = ViewerSessionDestination::Board {
        id: board,
        selection: BoardSelectionToken::all(),
        active: Some(active),
    };
    store.checkpoint_viewer_session(&next)?;
    let restored = restored_board(&mut store)?;
    assert_eq!(restored.document.revision, revision);
    assert_eq!(restored.document.camera, next.board.ok_or("board")?.camera);
    assert_eq!(restored.selection.active, Some(active));
    assert_eq!(ready(&mut store)?.generation, next.generation);
    assert!(matches!(
        store.checkpoint_viewer_session(&first),
        Err(CatalogError::ViewerSessionSuperseded)
    ));
    assert_eq!(store.board_document(board)?.camera, restored.document.camera);
    Ok(())
}

#[test]
fn view_rolls_back_atomically_and_replays_a_lost_commit_response() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("view.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    note(&mut store, board)?;
    let first = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&first)?;
    let before = store.board_document(board)?;
    let history = store.board_history_status(board)?;
    let original = stored_bytes(&store)?;
    let mut pending = view(&mut store, board)?;
    pending.board.as_mut().ok_or("board")?.camera.x += 40.0;
    for stage in [
        CheckpointStep::BeforeMutation,
        CheckpointStep::CameraWritten,
        CheckpointStep::SessionWritten,
    ] {
        assert!(
            store
                .checkpoint_viewer_session_with_hook(&pending, &mut |actual| {
                    if actual == stage {
                        Err(CatalogError::InvalidViewerSession)
                    } else {
                        Ok(())
                    }
                })
                .is_err()
        );
        assert_eq!(store.board_document(board)?, before);
        assert_eq!(store.board_history_status(board)?, history);
        assert_eq!(stored_bytes(&store)?, original);
    }
    assert!(
        store
            .checkpoint_viewer_session_with_hook(&pending, &mut |actual| {
                if actual == CheckpointStep::Committed {
                    Err(CatalogError::Sqlite(rusqlite::Error::ExecuteReturnedResults))
                } else {
                    Ok(())
                }
            })
            .is_err()
    );
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let receipt = store.checkpoint_viewer_session(&pending)?;
    assert!(receipt.replayed && receipt.camera_revision.is_none());
    assert_eq!(receipt.committed_revision, Some(before.revision));
    assert_eq!(
        store.board_document(board)?.camera,
        pending.board.ok_or("board")?.camera
    );
    assert_eq!(store.board_history_status(board)?, history);
    assert_eq!(ready(&mut store)?.generation, pending.generation);
    store.quick_check()?;
    Ok(())
}

#[test]
fn view_keeps_strict_content_revision_validation() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = view(&mut store, board)?;
    note(&mut store, board)?;
    let before = store.board_document(board)?;
    assert!(matches!(
        store.checkpoint_viewer_session(&request),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(store.board_document(board)?, before);
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
    Ok(())
}

#[test]
fn document_encoding_replays_a_legacy_record_without_changing_its_hash() -> TestResult {
    // Golden encoding from the format-1 envelope at ff3cf92, before camera_mode existed.
    const LEGACY: &str = r#"{"generation":1,"destination":{"kind":"board","id":"00000000-0000-0000-0000-000000000001","selection":{"all":true,"exceptions":[]},"active":null},"board":{"expected_revision":0,"camera":{"x":10.0,"y":-20.0,"log2_zoom":3.0}},"saved_at_ms":42}"#;
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::from_u128(1);
    store.create_board_document(board, "Legacy", 1)?;
    let request = ViewerSessionCheckpoint {
        generation: store.reserve_viewer_session_generation()?,
        destination: ViewerSessionDestination::Board {
            id: board,
            selection: BoardSelectionToken::all(),
            active: None,
        },
        board: Some(ViewerSessionBoardCheckpoint {
            expected_revision: 0,
            camera: BoardCamera::new(10.0, -20.0, 3.0)?,
            camera_mode: ViewerSessionCameraMode::Document,
        }),
        saved_at_ms: 42,
    };
    assert_eq!(encode(&request)?, LEGACY.as_bytes());
    let hash = Sha256::digest(LEGACY.as_bytes()).to_vec();
    let destination = serde_json::to_string(&request.destination)?;
    store.connection.execute(
        "UPDATE boards SET camera_x=10,camera_y=-20,camera_log2_zoom=3,revision=1,updated_at=42 WHERE id=?1",
        [board],
    )?;
    store.connection.execute("INSERT INTO viewer_session(singleton,format,generation,destination,request_hash,committed_revision,checksum) VALUES (1,1,1,?1,?2,1,?3)", params![destination,hash,checksum(1, &destination, &hash, Some(1))?])?;
    let before = stored_bytes(&store)?;
    let changes = store.connection.total_changes();
    let receipt = store.checkpoint_viewer_session(&request)?;
    assert!(receipt.replayed && receipt.camera_revision.is_some());
    assert_eq!(receipt.committed_revision, Some(1));
    assert_eq!(stored_bytes(&store)?, before);
    assert_eq!(store.connection.total_changes(), changes);
    Ok(())
}

#[test]
fn cold_and_cached_view_reads_agree_and_reject_a_superseded_document_receipt() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("view.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    let active = note(&mut store, board)?;
    let old_document = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&old_document)?;
    let mut request = view(&mut store, board)?;
    request.board.as_mut().ok_or("board")?.camera.x += 10.0;
    request.destination = ViewerSessionDestination::Board {
        id: board,
        selection: BoardSelectionToken::all(),
        active: Some(active),
    };
    store.checkpoint_viewer_session(&request)?;
    let expected = store.board_document(board)?;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let changes = store.connection.total_changes();
    for _ in 0..3 {
        let restored = restored_board(&mut store)?;
        assert_eq!(restored.document, expected);
        assert_eq!(restored.selection.active, Some(active));
        assert_eq!(restored.selection.snapshot.revision, expected.revision);
        assert_eq!(restored.selection.snapshot.count, 1);
        assert!(matches!(
            store.checkpoint_viewer_session(&old_document),
            Err(CatalogError::ViewerSessionSuperseded)
        ));
        assert_eq!(store.board_document(board)?, expected);
    }
    assert_eq!(store.connection.total_changes(), changes);
    Ok(())
}

#[test]
fn view_keeps_spatial_continuations_and_overview_at_the_captured_revision() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    for _ in 0..3 {
        note(&mut store, board)?;
    }
    let revision = store.board_document(board)?.revision;
    let bounds = crate::BoardSpatialBounds {
        min_x: -100.0,
        min_y: -100.0,
        max_x: 100.0,
        max_y: 100.0,
    };
    let first = store.board_viewport_page(board, revision, bounds, None, 1)?;
    let cursor = first.next.as_ref().ok_or("missing continuation")?;
    let overview = store.board_overview(board, revision, bounds, 4, 4)?;
    let request = view(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    let next = store.board_viewport_page(board, revision, bounds, Some(cursor), 1)?;
    assert_eq!(next.revision, revision);
    assert_eq!(next.nodes.len(), 1);
    assert_ne!(first.nodes[0].node.id, next.nodes[0].node.id);
    assert_eq!(store.board_overview(board, revision, bounds, 4, 4)?, overview);
    Ok(())
}
