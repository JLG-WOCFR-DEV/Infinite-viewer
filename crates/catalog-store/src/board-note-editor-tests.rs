use super::*;
use crate::{BoardMarqueeMode, BoardSelectionToken, BoardSpatialBounds};

#[test]
fn note_read_keeps_revision_identity_text_and_history_across_reopen() -> TestResult {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = document(&mut store)?;
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let original = "  Bonjour\r\n中文\t🙂  ";
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id,
                text: original.into(),
                parent: None,
                transform: transform(20.0)?,
            }],
        },
    )?;
    let (_, before, _) = store.board_document_status(board)?;
    assert_eq!(store.board_note_text(board, 1, id)?.as_deref(), Some(original));
    assert_eq!(
        store.board_document_status(board)?.1.undo_count,
        before.undo_count
    );
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetNote {
                id,
                text: String::new(),
            }],
        },
    )?;
    assert!(matches!(
        store.board_note_text(board, 1, id),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(store.board_note_text(board, 2, id)?, Some(String::new()));
    apply(&mut store, board, &BoardCommand::Undo)?;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    assert_eq!(store.board_note_text(board, 3, id)?.as_deref(), Some(original));
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_note_text(board, 4, id)?, Some(String::new()));
    store.quick_check()?;
    Ok(())
}

#[test]
fn note_reads_reject_foreign_removed_deleted_or_stale_contexts_and_hide_collapsed_descendants() -> TestResult
{
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let other = document(&mut store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let id = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform: transform(0.0)?,
                },
                BoardNodeMutation::AddNote {
                    id,
                    parent: Some(group),
                    transform: transform(20.0)?,
                    text: "Note".into(),
                },
            ],
        },
    )?;
    assert!(store.board_note_text(board, 1, group)?.is_none());
    assert!(store.board_note_text(other, 0, id).is_err());
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::SetFlags {
                id: group,
                locked: true,
                collapsed: true,
            }],
        },
    )?;
    assert!(store.board_note_text(board, 2, id)?.is_none());
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id }],
        },
    )?;
    assert!(store.board_note_text(board, 3, id).is_err());
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert!(store.board_note_text(board, 4, id).is_err());
    Ok(())
}

#[test]
fn unique_selection_identity_covers_all_explicit_exclusion_and_marquee_paths() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let first = BoardNodeId::new(Uuid::new_v4())?;
    let second = BoardNodeId::new(Uuid::new_v4())?;
    let note = |id, x| -> Result<BoardNodeMutation, CatalogError> {
        Ok(BoardNodeMutation::AddNote {
            id,
            text: "Note".into(),
            parent: None,
            transform: transform(x)?,
        })
    };
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![note(first, 0.0)?],
        },
    )?;
    assert_eq!(
        store
            .board_selection_snapshot(board, 1, &BoardSelectionToken::all())?
            .single_node,
        Some(first)
    );
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![note(second, 1_000.0)?],
        },
    )?;
    assert!(
        store
            .board_selection_snapshot(board, 2, &BoardSelectionToken::all())?
            .single_node
            .is_none()
    );
    let mut token = BoardSelectionToken::default();
    token.point(Some(first), false)?;
    assert_eq!(
        store.board_selection_snapshot(board, 2, &token)?.single_node,
        Some(first)
    );
    let mut all_except = BoardSelectionToken::all();
    all_except.point(Some(first), true)?;
    assert_eq!(
        store.board_selection_snapshot(board, 2, &all_except)?.single_node,
        Some(second)
    );
    let marquee = store.board_marquee_selection(
        board,
        2,
        BoardSpatialBounds {
            min_x: -1.0,
            max_x: 400.0,
            min_y: 0.0,
            max_y: 200.0,
        },
        &BoardSelectionToken::default(),
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(marquee.snapshot.single_node, Some(first));
    assert!(
        store
            .board_selection_snapshot(board, 2, &BoardSelectionToken::default())?
            .single_node
            .is_none()
    );
    Ok(())
}
