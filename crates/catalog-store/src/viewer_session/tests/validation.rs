use super::*;

#[test]
fn concurrent_connections_reserve_unique_monotone_generations() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("concurrent.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let mut threads = Vec::new();
    // Open every connection before starting the barrier: an open failure must not strand peers.
    let stores = (0..8)
        .map(|_| CatalogStore::open(&config))
        .collect::<Result<Vec<_>, _>>()?;
    for mut store in stores {
        let barrier = std::sync::Arc::clone(&barrier);
        threads.push(std::thread::spawn(move || -> Result<u64, CatalogError> {
            barrier.wait();
            store.reserve_viewer_session_generation()
        }));
    }
    let mut values = Vec::new();
    for thread in threads {
        values.push(thread.join().map_err(|_| "reservation thread panicked")??);
    }
    values.sort_unstable();
    assert_eq!(values, (1..=8).collect::<Vec<_>>());
    assert_eq!(store.reserve_viewer_session_generation()?, 9);
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
    Ok(())
}

#[test]
fn structurally_invalid_or_oversized_destination_is_not_normalized_into_a_valid_session() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    let (_, hash, _) = stored_bytes(&store)?;
    for payload in [
        format!(
            r#"{{"kind":"board","id":"{board}","selection":{{"all":true,"exceptions":["00000000-0000-0000-0000-000000000000"]}},"active":null}}"#
        ),
        format!(
            r#"{{"kind":"board","id":"{board}","selection":{{"all":true,"exceptions":[],"ignored":"value"}},"active":null}}"#
        ),
        r#"{"kind":"sources"}"#.into(),
    ] {
        let sum = checksum(1, &payload, &hash, Some(1))?;
        store.connection.execute(
            "UPDATE viewer_session SET destination=?1,checksum=?2",
            params![payload, sum],
        )?;
        assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
        assert!(store.reserve_viewer_session_generation().is_err());
        assert_eq!(stored_bytes(&store)?.0, payload);
    }
    let oversized = "é".repeat(MAX_DESTINATION_BYTES / 2 + 1);
    assert!(
        store
            .connection
            .execute("UPDATE viewer_session SET destination=?1", [&oversized])
            .is_err()
    );
    store
        .connection
        .execute_batch("PRAGMA ignore_check_constraints=ON")?;
    store
        .connection
        .execute("UPDATE viewer_session SET destination=?1", [oversized])?;
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
    Ok(())
}

#[test]
fn session_ahead_of_clock_is_corrupt_without_counter_repair() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let request = checkpoint(&mut store, board)?;
    store.checkpoint_viewer_session(&request)?;
    store
        .connection
        .execute("UPDATE viewer_session_clock SET generation=0", [])?;
    let changes = store.connection.total_changes();
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Corrupt));
    assert!(store.reserve_viewer_session_generation().is_err());
    assert!(store.checkpoint_viewer_session(&request).is_err());
    assert_eq!(store.connection.total_changes(), changes);
    Ok(())
}

#[test]
fn invalid_active_or_revision_cannot_publish_camera_or_destination() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let active = note(&mut store, board)?;
    let document = store.board_document(board)?;
    let mut request = checkpoint(&mut store, board)?;
    request.destination = ViewerSessionDestination::Board {
        id: board,
        selection: BoardSelectionToken::default(),
        active: Some(active),
    };
    assert!(store.checkpoint_viewer_session(&request).is_err());
    request.destination = ViewerSessionDestination::Board {
        id: board,
        selection: BoardSelectionToken::all(),
        active: Some(active),
    };
    request.board.as_mut().ok_or("board")?.expected_revision += 1;
    assert!(matches!(
        store.checkpoint_viewer_session(&request),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(store.board_document(board)?, document);
    assert!(matches!(store.read_viewer_session()?, ViewerSessionRead::Legacy));
    Ok(())
}

#[test]
fn replay_after_group_collapse_preserves_receipt_and_normalizes_active() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let active = note(&mut store, board)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform: BoardTransform {
                        rect: CanvasRect::new(1.0, 2.0, 300.0, 400.0)?,
                        rotation_degrees: 0.0,
                        crop: None,
                    },
                },
                BoardNodeMutation::SetParent {
                    id: active,
                    parent: Some(group),
                },
            ],
        },
    )?;
    let mut request = checkpoint(&mut store, board)?;
    if let ViewerSessionDestination::Board { active: value, .. } = &mut request.destination {
        *value = Some(active);
    }
    let original = store.checkpoint_viewer_session(&request)?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetFlags {
                id: group,
                locked: false,
                collapsed: true,
            }],
        },
    )?;
    let replay = store.checkpoint_viewer_session(&request)?;
    assert!(replay.replayed && replay.camera_revision.is_none());
    assert_eq!(replay.committed_revision, original.committed_revision);
    let restored = restored_board(&mut store)?;
    assert_eq!(restored.selection.snapshot.count, 1);
    assert!(restored.selection.active.is_none());
    assert!(restored.selection.token.contains(active));
    Ok(())
}
