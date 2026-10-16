use super::*;
use crate::{BoardCommand, BoardNodeMutation, BoardTransform, CanvasRect};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn note(id: BoardNodeId, parent: Option<BoardNodeId>, x: f64) -> Result<BoardNodeMutation, CatalogError> {
    Ok(BoardNodeMutation::AddNote {
        id,
        parent,
        text: "Synthetic".into(),
        transform: BoardTransform {
            rect: CanvasRect::new(x, 0.0, 10.0, 20.0)?,
            rotation_degrees: 90.0,
            crop: None,
        },
    })
}
fn edit(store: &mut CatalogStore, board: Uuid, nodes: Vec<BoardNodeMutation>) -> Result<u64, CatalogError> {
    let revision = store.board_document(board)?.revision;
    Ok(store
        .apply_board_operation(
            board,
            revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes { mutations: nodes },
            1,
        )?
        .current_revision)
}
#[test]
fn visible_fit_includes_nonresident_rotated_notes_and_excludes_collapsed_descendants() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Fit", 1)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    let far = BoardNodeId::new(Uuid::new_v4())?;
    let rev = edit(
        &mut store,
        board,
        vec![
            BoardNodeMutation::AddGroup {
                id: group,
                parent: None,
                transform: BoardTransform {
                    rect: CanvasRect::new(0.0, 0.0, 30.0, 40.0)?,
                    rotation_degrees: 0.0,
                    crop: None,
                },
            },
            note(child, Some(group), -900_000_000.0)?,
            note(far, None, 900_000_000.125)?,
            BoardNodeMutation::SetFlags {
                id: group,
                locked: false,
                collapsed: true,
            },
        ],
    )?;
    let all = store
        .board_visible_extent(board, rev, &BoardFitTarget::All)?
        .bounds
        .ok_or("missing extent")?;
    assert_eq!(all.min_x.to_bits(), 0.0_f64.to_bits());
    assert!((all.max_x - 900_000_015.125).abs() < 1e-6);
    let far_bounds = store
        .board_visible_extent(board, rev, &BoardFitTarget::Nodes(vec![far]))?
        .bounds
        .ok_or("missing selection")?;
    assert!((far_bounds.min_x - 899_999_995.125).abs() < 1e-6);
    assert!(
        store
            .board_visible_extent(board, rev, &BoardFitTarget::Nodes(vec![child]))?
            .bounds
            .is_none()
    );
    let except = store
        .board_visible_extent(board, rev, &BoardFitTarget::AllExcept(vec![far]))?
        .bounds
        .ok_or("group extent")?;
    assert_eq!(except.max_x.to_bits(), 30.0_f64.to_bits());
    let rev2 = edit(
        &mut store,
        board,
        vec![BoardNodeMutation::SetFlags {
            id: group,
            locked: false,
            collapsed: false,
        }],
    )?;
    assert!(
        store
            .board_visible_extent(board, rev2, &BoardFitTarget::All)?
            .bounds
            .ok_or("open group")?
            .min_x
            < -900_000_000.0
    );
    assert!(matches!(
        store.board_visible_extent(board, rev, &BoardFitTarget::All),
        Err(CatalogError::BoardRevisionConflict)
    ));
    Ok(())
}
#[test]
fn fit_targets_reject_foreign_duplicate_missing_and_oversized_ids_and_keep_empty_empty() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Empty", 1)?;
    assert!(
        store
            .board_visible_extent(board, 0, &BoardFitTarget::All)?
            .bounds
            .is_none()
    );
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let rev = edit(&mut store, board, vec![note(id, None, 0.0)?])?;
    assert!(
        store
            .board_visible_extent(board, rev, &BoardFitTarget::Nodes(vec![]))?
            .bounds
            .is_none()
    );
    let other = Uuid::new_v4();
    store.create_board_document(other, "Other", 1)?;
    assert!(matches!(
        store.board_visible_extent(other, 0, &BoardFitTarget::Nodes(vec![id])),
        Err(CatalogError::InvalidBoardOperation)
    ));
    assert!(matches!(
        store.board_visible_extent(board, rev, &BoardFitTarget::Nodes(vec![id, id])),
        Err(CatalogError::InvalidBoardOperation)
    ));
    assert!(matches!(
        store.board_visible_extent(board, rev, &BoardFitTarget::AllExcept(vec![id; 1025])),
        Err(CatalogError::BoardOperationLimit)
    ));
    let rev2 = edit(&mut store, board, vec![BoardNodeMutation::Remove { id }])?;
    assert!(matches!(
        store.board_visible_extent(board, rev2, &BoardFitTarget::Nodes(vec![id])),
        Err(CatalogError::InvalidBoardOperation)
    ));
    Ok(())
}
#[test]
fn hierarchy_cache_preserves_depth_limit_and_rejects_corrupt_cycles() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Depth", 1)?;
    let mut parent = None;
    let mut chain = Vec::new();
    for _ in 0..65 {
        let id = Uuid::new_v4();
        store.connection.execute("INSERT INTO board_nodes(id,board_id,parent_id,node_kind,x,y,width,height,updated_at) VALUES (?1,?2,?3,'group',0,0,10,10,1)",params![id,board,parent])?;
        chain.push(id);
        parent = Some(id);
    }
    let tx = store.connection.transaction()?;
    let mut visibility = BoardVisibility::default();
    assert!(!visibility.hidden(&tx, board, Some(chain[63]))?);
    assert!(matches!(
        visibility.hidden(&tx, board, Some(chain[64])),
        Err(CatalogError::InvalidBoardOperation)
    ));
    tx.rollback()?;
    store.connection.execute(
        "UPDATE board_nodes SET parent_id=?2 WHERE id=?1",
        params![chain[0], chain[1]],
    )?;
    assert!(matches!(
        store.board_visible_extent(board, 0, &BoardFitTarget::All),
        Err(CatalogError::InvalidBoardOperation)
    ));
    Ok(())
}
