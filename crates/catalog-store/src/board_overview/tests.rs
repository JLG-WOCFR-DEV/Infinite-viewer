use super::*;
use crate::{BoardCommand, BoardNodeId, BoardNodeMutation};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn bounds() -> BoardSpatialBounds {
    BoardSpatialBounds {
        min_x: -1.0,
        max_x: 17_000_000.0,
        min_y: -1.0,
        max_y: 10_000_000.0,
    }
}
#[test]
fn overview_represents_all_50k_nodes_with_bounded_cells_and_no_payload_hydration() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Overview", 1)?;
    let tx = store.connection.transaction()?;
    {
        let mut insert=tx.prepare("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,'note',?3,?4,320,160,'{\"text\":\"Synthetic\"}',1)")?;
        for index in 0..50_000_u32 {
            insert.execute(params![
                Uuid::new_v4(),
                board,
                f64::from(index) * 340.0,
                f64::from(index) * 200.0
            ])?;
        }
    }
    tx.commit()?;
    let overview = store.board_overview(board, 0, bounds(), 64, 32)?;
    assert_eq!(overview.visible_nodes, 50_000);
    assert_eq!(overview.scanned_candidates, 50_000);
    assert!(overview.cells.len() <= MAX_BOARD_OVERVIEW_CELLS);
    assert_eq!(overview.cells.iter().map(|c| c.count).sum::<u32>(), 50_000);
    assert_eq!(
        overview.cells.iter().map(|c| c.non_image_count).sum::<u32>(),
        50_000
    );
    assert!(overview.cells.iter().any(|c| c.bounds.max_x > 16_999_000.0));
    assert!(
        overview
            .cells
            .iter()
            .all(|c| c.center[0].is_finite() && c.center[1].is_finite())
    );
    assert!(!format!("{overview:?}").contains("Synthetic"));
    Ok(())
}
#[test]
fn overview_honors_collapse_exact_rotation_and_revision_and_keeps_empty_empty() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Visible", 1)?;
    assert!(store.board_overview(board, 0, bounds(), 64, 32)?.cells.is_empty());
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let hidden = BoardNodeId::new(Uuid::new_v4())?;
    let rect = BoardTransform {
        rect: CanvasRect::new(0.0, 0.0, 100.0, 1.0)?,
        rotation_degrees: 45.0,
        crop: None,
    };
    let rev = store
        .apply_board_operation(
            board,
            0,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: vec![
                    BoardNodeMutation::AddGroup {
                        id: group,
                        parent: None,
                        transform: BoardTransform {
                            rect: CanvasRect::new(1000.0, 1000.0, 10.0, 10.0)?,
                            rotation_degrees: 0.0,
                            crop: None,
                        },
                    },
                    BoardNodeMutation::AddNote {
                        id: hidden,
                        parent: Some(group),
                        text: "Hidden".into(),
                        transform: rect,
                    },
                    BoardNodeMutation::SetFlags {
                        id: group,
                        locked: false,
                        collapsed: true,
                    },
                ],
            },
            1,
        )?
        .current_revision;
    let small = BoardSpatialBounds {
        min_x: -1.0,
        max_x: 101.0,
        min_y: -40.0,
        max_y: 40.0,
    };
    assert_eq!(store.board_overview(board, rev, small, 16, 16)?.visible_nodes, 0);
    let rev2 = store
        .apply_board_operation(
            board,
            rev,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: vec![BoardNodeMutation::SetFlags {
                    id: group,
                    locked: false,
                    collapsed: false,
                }],
            },
            1,
        )?
        .current_revision;
    assert_eq!(store.board_overview(board, rev2, small, 16, 16)?.visible_nodes, 1);
    let point = BoardSpatialBounds {
        min_x: 50.0,
        max_x: 50.0,
        min_y: 0.5,
        max_y: 0.5,
    };
    let at_point = store.board_overview(board, rev2, point, 64, 32)?;
    assert_eq!(at_point.visible_nodes, 1);
    assert_eq!(at_point.cells[0].column, 0);
    assert_eq!(at_point.cells[0].row, 0);
    let missed = BoardSpatialBounds {
        min_x: 14.0,
        max_x: 16.0,
        min_y: 30.0,
        max_y: 32.0,
    };
    assert_eq!(store.board_overview(board, rev2, missed, 8, 8)?.visible_nodes, 0);
    assert!(matches!(
        store.board_overview(board, rev, small, 16, 16),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert!(store.board_overview(board, rev2, small, 65, 32).is_err());
    Ok(())
}
