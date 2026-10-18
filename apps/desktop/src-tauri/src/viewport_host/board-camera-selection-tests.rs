use super::*;

#[test]
fn camera_ack_retains_selection_identity_and_never_promotes_an_obsolete_snapshot()
-> Result<(), Box<dyn std::error::Error>> {
    let mut store = catalog_store::CatalogStore::open_in_memory(false)?;
    let board = uuid::Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        uuid::Uuid::new_v4(),
        &catalog_store::BoardCommand::CreateDocument {
            name: "Fixture".into(),
        },
        1,
    )?;
    let active = catalog_store::BoardNodeId::new(uuid::Uuid::new_v4())?;
    store.apply_board_operation(
        board,
        0,
        uuid::Uuid::new_v4(),
        &catalog_store::BoardCommand::EditNodes {
            mutations: vec![catalog_store::BoardNodeMutation::AddNote {
                id: active,
                text: "Selected note".into(),
                parent: None,
                transform: catalog_store::BoardTransform {
                    rect: catalog_store::CanvasRect::new(0.0, 0.0, 20.0, 10.0)?,
                    rotation_degrees: 0.0,
                    crop: None,
                },
            }],
        },
        1,
    )?;
    let token = catalog_store::BoardSelectionToken::all();
    let snapshot = store.board_selection_snapshot(board, 1, &token)?;
    assert_eq!(snapshot.count, 1);
    assert_eq!(snapshot.single_node, Some(active));
    let mut memory = BoardSelectionMemory {
        token: token.clone(),
        active: Some(active),
        snapshot: Some(snapshot),
        epoch: 7,
    };
    let command = catalog_store::BoardCommand::SaveCamera {
        camera: BoardCamera::new(25.0, 40.0, 1.0)?,
    };
    let proof = store
        .apply_board_operation(board, 1, uuid::Uuid::new_v4(), &command, 2)?
        .camera_revision
        .ok_or("missing camera proof")?;
    memory.acknowledge_camera_revision(uuid::Uuid::new_v4(), proof);
    assert_eq!(memory.snapshot.map(|s| s.revision), Some(1));
    memory.acknowledge_camera_revision(board, proof);
    assert_eq!(memory.snapshot.map(|s| s.revision), Some(2));
    assert_eq!(memory.token, token);
    assert_eq!(memory.active, Some(active));
    assert_eq!(memory.epoch, 7);
    assert_eq!(
        memory.snapshot.map(|s| (s.count, s.single_node, s.bounds)),
        Some((snapshot.count, snapshot.single_node, snapshot.bounds))
    );
    memory.snapshot = Some(snapshot);
    let later = store
        .apply_board_operation(board, 2, uuid::Uuid::new_v4(), &command, 3)?
        .camera_revision
        .ok_or("missing later proof")?;
    memory.acknowledge_camera_revision(board, later);
    assert_eq!(memory.snapshot.map(|s| s.revision), Some(1));
    Ok(())
}

#[test]
fn prepared_selection_distinguishes_snapshot_refresh_from_semantic_change()
-> Result<(), Box<dyn std::error::Error>> {
    let snapshot = catalog_store::BoardSelectionSnapshot {
        revision: 2,
        count: 0,
        single_node: None,
        bounds: None,
    };
    let (empty, changed) = BoardSelectionMemory::prepared(
        None,
        catalog_store::BoardSelectionToken::default(),
        None,
        snapshot,
    );
    assert!(!changed);
    assert_eq!(empty.epoch, 1);
    let (refreshed, changed) = BoardSelectionMemory::prepared(
        Some(&empty),
        empty.token.clone(),
        None,
        catalog_store::BoardSelectionSnapshot {
            revision: 3,
            ..snapshot
        },
    );
    assert!(!changed);
    assert_eq!(refreshed.epoch, empty.epoch);
    assert_eq!(refreshed.snapshot.map(|value| value.revision), Some(3));
    let active = catalog_store::BoardNodeId::new(uuid::Uuid::new_v4())?;
    let prior = BoardSelectionMemory {
        active: Some(active),
        epoch: 8,
        ..empty
    };
    let (normalized, changed) =
        BoardSelectionMemory::prepared(Some(&prior), prior.token.clone(), None, snapshot);
    assert!(changed);
    assert_eq!(normalized.epoch, 9);
    assert_eq!(prior.active, Some(active));
    let (_, changed) = BoardSelectionMemory::prepared(
        Some(&normalized),
        catalog_store::BoardSelectionToken::all(),
        None,
        snapshot,
    );
    assert!(changed);
    Ok(())
}
