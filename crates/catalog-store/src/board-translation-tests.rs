use super::*;
use crate::{BoardCommand, BoardNodeMutation, BoardTransform, CatalogStore};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn create(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Translation".into(),
        },
        1,
    )?;
    Ok(id)
}
fn add(
    store: &mut CatalogStore,
    board: Uuid,
    parent: Option<BoardNodeId>,
    group: bool,
) -> Result<BoardNodeId, CatalogError> {
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let transform = BoardTransform {
        rect: CanvasRect::new(900_000_000.125, 20.25, 200.0, 100.0)?,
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
            text: "Private body must not be copied into geometry history".into(),
        }
    };
    store.apply_board_operation(
        board,
        store.board_document(board)?.revision,
        Uuid::new_v4(),
        &BoardCommand::EditNodes {
            mutations: vec![mutation],
        },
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
fn position(store: &CatalogStore, board: Uuid, id: BoardNodeId) -> Result<[f64; 2], CatalogError> {
    Ok(store.connection.query_row(
        "SELECT x,y FROM board_nodes WHERE board_id=?1 AND id=?2",
        params![board, id.uuid()],
        |r| Ok([r.get(0)?, r.get(1)?]),
    )?)
}
#[test]
fn translation_preserves_exact_positions_history_payloads_spatial_index_and_idempotence() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let before = position(&store, board, node)?;
    let mut selection = BoardSelectionToken::default();
    selection.point(Some(node), false)?;
    let command = BoardCommand::TranslateSelection {
        selection,
        delta: [0.013, -0.027],
    };
    let expected = store.board_document(board)?.revision;
    let operation = Uuid::new_v4();
    let result = store.apply_board_operation(board, expected, operation, &command, 2)?;
    let moved = position(&store, board, node)?;
    assert_position(moved, [before[0] + 0.013, before[1] - 0.027]);
    assert!(
        store
            .apply_board_operation(board, expected, operation, &command, 2)?
            .replayed
    );
    assert_position(position(&store, board, node)?, moved);
    let json: String = store.connection.query_row(
        "SELECT before_json||after_json FROM board_history WHERE board_id=?1 AND operation_id=?2",
        params![board, operation],
        |r| r.get(0),
    )?;
    assert!(!json.contains("Private body"));
    assert!(json.len() < 200);
    assert_eq!(
        store.board_spatial_extent(board, result.current_revision)?.bounds,
        store
            .board_visible_extent(board, result.current_revision, &crate::BoardFitTarget::All)?
            .bounds
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_position(position(&store, board, node)?, before);
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_position(position(&store, board, node)?, moved);
    let body: String = store.connection.query_row(
        "SELECT payload_json FROM board_nodes WHERE id=?1",
        [node.uuid()],
        |r| r.get(0),
    )?;
    assert!(body.contains("Private body"));
    Ok(())
}
#[test]
fn selected_group_moves_collapsed_descendants_once_and_respects_locked_hierarchy() -> TestResult {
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
    let origin = position(&store, board, group)?;
    let mut selection = BoardSelectionToken::default();
    selection.point(Some(group), false)?;
    selection.point(Some(child), true)?;
    let revision = store.board_document(board)?.revision;
    let preview = store.board_translation_targets(board, revision, &selection)?;
    assert_eq!(
        preview
            .into_iter()
            .map(BoardNodeId::uuid)
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([group.uuid(), child.uuid()])
    );
    assert!(
        store
            .board_translation_targets(board, revision + 1, &selection)
            .is_err()
    );
    apply(
        &mut store,
        board,
        &BoardCommand::TranslateSelection {
            selection,
            delta: [40.0, 20.0],
        },
    )?;
    assert_position(
        position(&store, board, group)?,
        [origin[0] + 40.0, origin[1] + 20.0],
    );
    assert_position(position(&store, board, child)?, position(&store, board, group)?);
    assert_position(position(&store, board, locked)?, origin);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_position(position(&store, board, child)?, origin);
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetFlags {
                id: group,
                locked: true,
                collapsed: false,
            }],
        },
    )?;
    let rev = store.board_document(board)?.revision;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::TranslateSelection {
                selection: BoardSelectionToken::all(),
                delta: [40.0, 20.0]
            }
        )
        .is_err()
    );
    assert_eq!(store.board_document(board)?.revision, rev);
    Ok(())
}
#[test]
fn invalid_foreign_and_unrepresentable_translations_roll_back_positions_and_history() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let other = create(&mut store)?;
    let foreign = add(&mut store, other, None, false)?;
    let origin = position(&store, board, node)?;
    let rev = store.board_document(board)?.revision;
    let history = store.board_history_status(board)?;
    let mut selection = BoardSelectionToken::default();
    selection.point(Some(foreign), false)?;
    for command in [
        BoardCommand::TranslateSelection {
            selection,
            delta: [2.0, 1.0],
        },
        BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [f64::NAN, 0.0],
        },
        BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [1.0e15, 0.0],
        },
        BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [0.0, 0.0],
        },
    ] {
        assert!(apply(&mut store, board, &command).is_err());
        assert_position(position(&store, board, node)?, origin);
        assert_eq!(store.board_document(board)?.revision, rev);
        assert_eq!(store.board_history_status(board)?, history);
    }
    Ok(())
}
#[test]
fn translation_of_50000_nodes_is_one_history_entry_and_survives_reopen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let config = crate::CatalogStoreConfig::local_default(dir.path().join("fixture.sqlite"));
    let mut store = CatalogStore::open(&config)?;
    let board = create(&mut store)?;
    let first = Uuid::new_v4();
    {
        let tx = store.connection.transaction()?;
        {
            let mut stmt=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20,100,100,?4,'{\"text\":\"Synthetic\"}',1)")?;
            for index in 0..50_000 {
                let id = if index == 0 { first } else { Uuid::new_v4() };
                stmt.execute(params![id, board, f64::from(index) * 120.0, index])?;
            }
        }
        tx.commit()?;
    }
    let before = store.board_history_status(board)?.undo_count;
    apply(
        &mut store,
        board,
        &BoardCommand::TranslateSelection {
            selection: BoardSelectionToken::all(),
            delta: [0.125, 0.25],
        },
    )?;
    assert_eq!(store.board_history_status(board)?.undo_count, before + 1);
    let count: i64 = store.connection.query_row(
        "SELECT geometry_count FROM board_history WHERE board_id=?1 ORDER BY sequence DESC LIMIT 1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(count, 50_000);
    drop(store);
    let mut reopened = CatalogStore::open(&config)?;
    assert_position(
        position(&reopened, board, BoardNodeId::new(first)?)?,
        [0.125, 20.25],
    );
    apply(&mut reopened, board, &BoardCommand::Undo)?;
    assert_position(position(&reopened, board, BoardNodeId::new(first)?)?, [0.0, 20.0]);
    apply(&mut reopened, board, &BoardCommand::Redo)?;
    assert_position(
        position(&reopened, board, BoardNodeId::new(first)?)?,
        [0.125, 20.25],
    );
    apply(&mut reopened, board, &BoardCommand::Undo)?;
    apply(
        &mut reopened,
        board,
        &BoardCommand::Rename {
            name: "Branch".into(),
        },
    )?;
    let remaining: i64 = reopened.connection.query_row(
        "SELECT COUNT(*) FROM board_geometry_history WHERE board_id=?1",
        [board],
        |r| r.get(0),
    )?;
    assert_eq!(remaining, 0);
    Ok(())
}

fn assert_position(actual: [f64; 2], expected: [f64; 2]) {
    assert_eq!(actual.map(f64::to_bits), expected.map(f64::to_bits));
}

#[test]
fn cached_ancestors_still_reject_a_hierarchy_deeper_than_64() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    {
        let tx = store.connection.transaction()?;
        for index in 0_u128..66 {
            let id = Uuid::from_u128(index + 1);
            let parent = if index == 0 {
                None
            } else {
                Some(Uuid::from_u128(index))
            };
            tx.execute("INSERT INTO board_nodes(id,board_id,node_kind,parent_id,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'group',?3,0,0,10,10,0,'{}',1)",params![id,board,parent])?;
        }
        tx.commit()?;
    }
    let rev = store.board_document(board)?.revision;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::TranslateSelection {
                selection: BoardSelectionToken::all(),
                delta: [1.0, 1.0]
            }
        )
        .is_err()
    );
    assert_eq!(store.board_document(board)?.revision, rev);
    Ok(())
}

#[test]
fn external_gesture_fence_rejects_before_commit_and_never_reports_failure_after_commit() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let before = position(&store, board, node)?;
    let revision = store.board_document(board)?.revision;
    let history = store.board_history_status(board)?;
    let command = BoardCommand::TranslateSelection {
        selection: BoardSelectionToken::all(),
        delta: [10.0, 5.0],
    };
    let mut checks = 0;
    assert!(
        store
            .apply_board_operation_guarded(board, revision, Uuid::new_v4(), &command, 2, || {
                checks += 1;
                if checks == 3 {
                    Err(CatalogError::InvalidBoardOperation)
                } else {
                    Ok(())
                }
            })
            .is_err()
    );
    assert_position(position(&store, board, node)?, before);
    assert_eq!(store.board_history_status(board)?, history);
    assert_eq!(store.board_document(board)?.revision, revision);
    checks = 0;
    let receipt =
        store.apply_board_operation_guarded(board, revision, Uuid::new_v4(), &command, 2, || {
            checks += 1;
            if checks >= 4 {
                Err(CatalogError::InvalidBoardOperation)
            } else {
                Ok(())
            }
        })?;
    assert_eq!(checks, 3);
    assert_eq!(receipt.current_revision, revision + 1);
    assert_position(
        position(&store, board, node)?,
        [before[0] + 10.0, before[1] + 5.0],
    );
    Ok(())
}

#[test]
fn committed_translation_receipt_replays_after_scope_fence_expires_but_new_writes_stay_guarded() -> TestResult
{
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = create(&mut store)?;
    let node = add(&mut store, board, None, false)?;
    let before = position(&store, board, node)?;
    let revision = store.board_document(board)?.revision;
    let operation = Uuid::new_v4();
    let command = BoardCommand::TranslateSelection {
        selection: BoardSelectionToken::all(),
        delta: [8.0, 4.0],
    };
    let first = store.apply_board_operation_guarded(board, revision, operation, &command, 2, || Ok(()))?;
    let replay = store.apply_board_operation_guarded(board, revision, operation, &command, 3, || {
        Err(CatalogError::InvalidBoardOperation)
    })?;
    assert!(replay.replayed);
    assert_eq!(replay.committed_revision, first.committed_revision);
    assert_position(position(&store, board, node)?, [before[0] + 8.0, before[1] + 4.0]);
    let history = store.board_history_status(board)?;
    assert!(
        store
            .apply_board_operation_guarded(board, first.current_revision, Uuid::new_v4(), &command, 3, || {
                Err(CatalogError::InvalidBoardOperation)
            })
            .is_err()
    );
    let mismatched = BoardCommand::TranslateSelection {
        selection: BoardSelectionToken::all(),
        delta: [99.0, 4.0],
    };
    assert!(
        store
            .apply_board_operation_guarded(board, revision, operation, &mismatched, 3, || Ok(()))
            .is_err()
    );
    assert_eq!(store.board_history_status(board)?, history);
    assert_position(position(&store, board, node)?, [before[0] + 8.0, before[1] + 4.0]);
    Ok(())
}
