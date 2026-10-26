use super::*;
use crate::{BoardCommand, BoardNodeMutation, BoardTransform, CanvasRect};
use rusqlite::params;
type TestResult = Result<(), Box<dyn std::error::Error>>;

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

#[test]
fn restore_removes_foreign_ids_but_retains_tombstones_and_hidden_descendants() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    let foreign = Uuid::new_v4();
    store.create_board_document(board, "Restore", 1)?;
    store.create_board_document(foreign, "Foreign", 1)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    let removed = BoardNodeId::new(Uuid::new_v4())?;
    let outside = BoardNodeId::new(Uuid::new_v4())?;
    let unknown = BoardNodeId::new(Uuid::new_v4())?;
    let transform = BoardTransform {
        rect: CanvasRect::new(1.0, 2.0, 50.0, 60.0)?,
        rotation_degrees: 0.0,
        crop: None,
    };
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform,
                },
                BoardNodeMutation::AddNote {
                    id: child,
                    parent: Some(group),
                    text: "Child".into(),
                    transform,
                },
                BoardNodeMutation::AddNote {
                    id: removed,
                    parent: None,
                    text: "Tombstone".into(),
                    transform,
                },
            ],
        },
    )?;
    apply(
        &mut store,
        foreign,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id: outside,
                parent: None,
                text: "Foreign".into(),
                transform,
            }],
        },
    )?;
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
                BoardNodeMutation::Remove { id: removed },
            ],
        },
    )?;
    let mut token = BoardSelectionToken::default();
    for id in [child, removed, outside, unknown] {
        token.point(Some(id), true)?;
    }
    let revision = store.board_document(board)?.revision;
    assert!(store.board_selection_snapshot(board, revision, &token).is_err());
    let restored = store.restore_board_selection(board, &token, Some(child))?;
    assert_eq!(restored.token.exception_count(), 2);
    assert!(restored.token.contains(child) && restored.token.contains(removed));
    assert_eq!(restored.snapshot.count, 0);
    assert!(restored.snapshot.bounds.is_none());
    assert!(restored.active.is_none());
    assert!(store.board_selection_snapshot(board, revision, &token).is_err());
    apply(&mut store, board, &BoardCommand::Undo)?;
    let visible = store.restore_board_selection(board, &restored.token, Some(child))?;
    assert_eq!(visible.snapshot.revision, revision + 1);
    assert_eq!(visible.snapshot.count, 2);
    assert_eq!(visible.active, Some(child));
    let mut all = BoardSelectionToken::all();
    for id in [removed, outside, unknown] {
        all.point(Some(id), true)?;
    }
    let all = store.restore_board_selection(board, &all, Some(removed))?;
    assert_eq!(all.token.exception_count(), 1);
    assert_eq!(all.snapshot.count, 2);
    assert!(all.active.is_none());
    Ok(())
}

#[test]
fn restore_handles_one_hundred_thousand_occurrences_without_residency() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Large", 1)?;
    let mut token = BoardSelectionToken::default();
    let tx = store.connection.transaction()?;
    {
        let mut statement = tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,'note',?3,0,10,10,'{\"text\":\"Synthetic\"}',1)")?;
        for index in 1..=100_000_u32 {
            let id = BoardNodeId::new(Uuid::from_u128(u128::from(index)))?;
            statement.execute(params![id.uuid(), board, f64::from(index)])?;
            token.point(Some(id), true)?;
        }
    }
    tx.commit()?;
    let active = Some(BoardNodeId::new(Uuid::from_u128(100_000))?);
    for predicate in [token, BoardSelectionToken::all()] {
        let restored = store.restore_board_selection(board, &predicate, active)?;
        assert_eq!(restored.token, predicate);
        assert_eq!(restored.snapshot.count, 100_000);
        assert_eq!(restored.active, active);
        assert!(restored.snapshot.bounds.ok_or("missing bounds")?.max_x >= 100_010.0);
        let document = store.board_document(board)?;
        let checkpoint = crate::ViewerSessionCheckpoint {
            generation: store.reserve_viewer_session_generation()?,
            destination: crate::ViewerSessionDestination::Board {
                id: board,
                selection: predicate.clone(),
                active,
            },
            board: Some(crate::ViewerSessionBoardCheckpoint {
                camera_mode: crate::ViewerSessionCameraMode::Document,
                expected_revision: document.revision,
                camera: document.camera,
            }),
            saved_at_ms: 3,
        };
        store.checkpoint_viewer_session(&checkpoint)?;
        let crate::ViewerSessionRead::Ready(saved) = store.read_viewer_session()? else {
            return Err("missing durable session".into());
        };
        let crate::ViewerSessionRestoredDestination::Board(saved) = saved.destination else {
            return Err("missing durable board".into());
        };
        assert_eq!(saved.selection.token, predicate);
        assert_eq!(saved.selection.snapshot.count, 100_000);
        assert_eq!(saved.selection.active, active);
    }
    Ok(())
}

#[test]
fn restore_and_commands_reject_invalid_tokens_and_deleted_documents() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Invalid", 1)?;
    let token = BoardSelectionToken {
        all: false,
        exceptions: [Uuid::nil()].into(),
    };
    assert!(matches!(
        store.restore_board_selection(board, &token, None),
        Err(CatalogError::BoardOperationLimit)
    ));
    assert!(matches!(
        store.board_selection_snapshot(board, 0, &token),
        Err(CatalogError::BoardOperationLimit)
    ));
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert!(matches!(
        store.restore_board_selection(board, &BoardSelectionToken::all(), None),
        Err(CatalogError::BoardDocumentNotFound(_))
    ));
    Ok(())
}
