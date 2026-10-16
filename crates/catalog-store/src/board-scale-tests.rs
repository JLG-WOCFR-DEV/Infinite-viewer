use super::*;
use crate::{BoardCommand, BoardNodeId, BoardNodeMutation, BoardTransform, CatalogStore, CatalogStoreConfig};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn create(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument { name: "Scale".into() },
        1,
    )?;
    Ok(id)
}
fn apply(
    store: &mut CatalogStore,
    board: Uuid,
    command: &BoardCommand,
) -> Result<crate::BoardOperationReceipt, CatalogError> {
    store.apply_board_operation(
        board,
        store.board_document(board)?.revision,
        Uuid::new_v4(),
        command,
        2,
    )
}
fn add(
    store: &mut CatalogStore,
    board: Uuid,
    parent: Option<BoardNodeId>,
    group: bool,
) -> Result<BoardNodeId, CatalogError> {
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let transform = BoardTransform {
        rect: CanvasRect::new(900_000_000.125, 20.25, 200.5, 100.25)?,
        rotation_degrees: 45.0,
        crop: None,
    };
    let mutation = if group {
        BoardNodeMutation::AddGroup {
            id,
            parent,
            transform,
        }
    } else {
        BoardNodeMutation::AddNote {
            id,
            parent,
            transform,
            text: "Body unchanged".into(),
        }
    };
    apply(
        store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![mutation],
        },
    )?;
    Ok(id)
}
fn rect(store: &CatalogStore, board: Uuid, node: BoardNodeId) -> Result<[f64; 4], CatalogError> {
    Ok(store.connection.query_row(
        "SELECT x,y,width,height FROM board_nodes WHERE board_id=?1 AND id=?2",
        params![board, node.uuid()],
        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
    )?)
}
#[test]
fn proportional_scale_pins_anchor_replays_receipt_and_restores_exact_dimensions_with_mixed_history()
-> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let original = rect(&store, board, node)?;
    apply(
        &mut store,
        board,
        &BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [0.013, -0.027],
        },
    )?;
    let translated = rect(&store, board, node)?;
    let command = BoardCommand::ScaleSelection {
        selection: BoardSelectionToken::all(),
        anchor: [translated[0], translated[1]],
        factor: 1.501,
    };
    let revision = store.board_document(board)?.revision;
    let operation = Uuid::new_v4();
    store.apply_board_operation(board, revision, operation, &command, 3)?;
    let scaled = rect(&store, board, node)?;
    assert_eq!(
        scaled.map(f64::to_bits),
        [
            translated[0],
            translated[1],
            translated[2] * 1.501,
            translated[3] * 1.501
        ]
        .map(f64::to_bits)
    );
    assert!(
        store
            .apply_board_operation_guarded(board, revision, operation, &command, 3, || Err(
                CatalogError::InvalidBoardOperation
            ))?
            .replayed
    );
    assert_eq!(
        rect(&store, board, node)?.map(f64::to_bits),
        scaled.map(f64::to_bits)
    );
    let payload: (String, f64) = store.connection.query_row(
        "SELECT payload_json,rotation_degrees FROM board_nodes WHERE id=?1",
        [node.uuid()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert!(payload.0.contains("Body unchanged"));
    assert_eq!(payload.1.to_bits(), 45.0_f64.to_bits());
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        rect(&store, board, node)?.map(f64::to_bits),
        translated.map(f64::to_bits)
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        rect(&store, board, node)?.map(f64::to_bits),
        original.map(f64::to_bits)
    );
    apply(&mut store, board, &BoardCommand::Redo)?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(
        rect(&store, board, node)?.map(f64::to_bits),
        scaled.map(f64::to_bits)
    );
    store.quick_check()?;
    Ok(())
}
#[test]
fn scale_group_descendants_once_obeys_locks_and_rejects_invalid_or_partial_changes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let group = add(&mut store, board, None, true)?;
    let child = add(&mut store, board, Some(group), false)?;
    let locked = add(&mut store, board, Some(group), false)?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::SetFlags {
                    id: group,
                    locked: false,
                    collapsed: true,
                },
                BoardNodeMutation::SetFlags {
                    id: locked,
                    locked: true,
                    collapsed: false,
                },
            ],
        },
    )?;
    let original = rect(&store, board, child)?;
    let mut selection = BoardSelectionToken::default();
    selection.point(Some(group), false)?;
    selection.point(Some(child), true)?;
    apply(
        &mut store,
        board,
        &BoardCommand::ScaleSelection {
            selection,
            anchor: [original[0], original[1]],
            factor: 2.0,
        },
    )?;
    assert_eq!(
        rect(&store, board, child)?[2].to_bits(),
        (original[2] * 2.0).to_bits()
    );
    assert_eq!(
        rect(&store, board, group)?.map(f64::to_bits),
        rect(&store, board, child)?.map(f64::to_bits)
    );
    assert_eq!(
        rect(&store, board, locked)?.map(f64::to_bits),
        original.map(f64::to_bits)
    );
    let before = store.board_document(board)?.revision;
    let history = store.board_history_status(board)?;
    for factor in [0.0, -1.0, 1.0, f64::NAN, f64::INFINITY, 1.0e7, 1.0e-7, 5000.0] {
        assert!(
            apply(
                &mut store,
                board,
                &BoardCommand::ScaleSelection {
                    selection: BoardSelectionToken::all(),
                    anchor: [0.0, 0.0],
                    factor
                }
            )
            .is_err()
        );
    }
    assert_eq!(store.board_document(board)?.revision, before);
    assert_eq!(store.board_history_status(board)?, history);
    let other = create(&mut store)?;
    let foreign = add(&mut store, other, None, false)?;
    let mut selection = BoardSelectionToken::default();
    selection.point(Some(foreign), false)?;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::ScaleSelection {
                selection,
                anchor: [0.0, 0.0],
                factor: 2.0
            }
        )
        .is_err()
    );
    assert_eq!(store.board_document(board)?.revision, before);
    Ok(())
}
#[test]
fn scale_50000_nodes_survives_reopen_exact_undo_redo_and_prunes_both_geometry_tables() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    let last = BoardNodeId::new(Uuid::from_u128(50000))?;
    {
        let tx = store.connection.transaction()?;
        {
            let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20.125,100.25,80.5,?4,'{\"text\":\"Synthetic\"}',1)")?;
            for i in 1_u32..=50000 {
                insert.execute(params![
                    Uuid::from_u128(u128::from(i)),
                    board,
                    f64::from(i) * 120.0,
                    i64::from(i)
                ])?;
            }
        }
        tx.commit()?;
    }
    let before = rect(&store, board, last)?;
    apply(
        &mut store,
        board,
        &BoardCommand::ScaleSelection {
            selection: BoardSelectionToken::all(),
            anchor: [0.0, 0.0],
            factor: 1.125,
        },
    )?;
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    let changed = rect(&store, board, last)?;
    assert_eq!(changed.map(f64::to_bits), before.map(|v| (v * 1.125).to_bits()));
    let count: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_size_history WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(count, 50000);
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        rect(&store, board, last)?.map(f64::to_bits),
        before.map(f64::to_bits)
    );
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(
        rect(&store, board, last)?.map(f64::to_bits),
        changed.map(f64::to_bits)
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Branch".into(),
        },
    )?;
    let count: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_size_history WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(count, 0);
    let count: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_geometry_history WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(count, 0);
    let bytes: i64 = store.connection.query_row(
        "SELECT SUM(byte_count) FROM board_history WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert!(bytes <= 32 * 1024 * 1024);
    store.quick_check()?;
    Ok(())
}
#[test]
fn migration_26_preserves_legacy_translation_history_and_rolls_back_on_failure() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(dir.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let before = rect(&store, board, node)?;
    apply(
        &mut store,
        board,
        &BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [1.0, 2.0],
        },
    )?;
    store
        .connection
        .execute_batch("DROP TABLE board_size_history; DELETE FROM schema_migrations WHERE version=26;")?;
    assert_eq!(store.schema_version()?, 25);
    assert!(
        crate::apply_migration(
            &mut store.connection,
            26,
            "CREATE TABLE board_size_history(dummy INTEGER); INVALID STATEMENT;"
        )
        .is_err()
    );
    assert_eq!(store.schema_version()?, 25);
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, 26);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        rect(&store, board, node)?.map(f64::to_bits),
        before.map(f64::to_bits)
    );
    apply(&mut store, board, &BoardCommand::Redo)?;
    apply(
        &mut store,
        board,
        &BoardCommand::ScaleSelection {
            selection: BoardSelectionToken::all(),
            anchor: [before[0], before[1]],
            factor: 1.5,
        },
    )?;
    store.quick_check()?;
    Ok(())
}
