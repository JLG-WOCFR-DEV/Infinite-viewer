use super::*;
use crate::{BoardCommand, BoardNodeId, BoardNodeMutation, CatalogStoreConfig};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn apply(store: &mut CatalogStore, board: Uuid, command: &BoardCommand) -> Result<(), CatalogError> {
    let revision = store.board_document(board)?.revision;
    store.apply_board_operation(board, revision, Uuid::new_v4(), command, 1)?;
    Ok(())
}
fn document(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Spatial".into(),
        },
        1,
    )?;
    Ok(board)
}
fn transform(x: f64, y: f64, width: f64, height: f64, rotation: f64) -> Result<BoardTransform, CatalogError> {
    Ok(BoardTransform {
        rect: CanvasRect::new(x, y, width, height)?,
        rotation_degrees: rotation,
        crop: None,
    })
}
fn note(
    store: &mut CatalogStore,
    board: Uuid,
    transform: BoardTransform,
) -> Result<BoardNodeId, CatalogError> {
    let id = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::AddNote {
                id,
                text: "Été 中文".into(),
                parent: None,
                transform,
            }],
        },
    )?;
    Ok(id)
}
fn bounds(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> BoardSpatialBounds {
    BoardSpatialBounds {
        min_x,
        max_x,
        min_y,
        max_y,
    }
}
fn integrity(store: &CatalogStore) -> TestResult {
    assert_eq!(
        store
            .connection
            .query_row("SELECT rtreecheck('board_spatial_index')", [], |r| r
                .get::<_, String>(0))?,
        "ok"
    );
    let mut statement = store.connection.prepare("PRAGMA foreign_key_check")?;
    assert!(statement.query([])?.next()?.is_none());
    let counts = store.connection.query_row(
        "SELECT (SELECT COUNT(*) FROM board_spatial_entries),(SELECT COUNT(*) FROM board_spatial_index)",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
    )?;
    assert_eq!(counts.0, counts.1);
    Ok(())
}
#[test]
fn exact_rotation_and_far_world_precision_filter_conservative_candidates() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let diamond = note(&mut store, board, transform(0.0, 0.0, 100.0, 100.0, 45.0)?)?;
    let far = note(
        &mut store,
        board,
        transform(900_000_000.0, -900_000_000.0, 0.125, 0.125, 0.0)?,
    )?;
    // Centre/half-width arithmetic used to lose the far edge by an f64 ULP.
    let edge = note(&mut store, board, transform(700_000_000.0, 0.0, 0.1, 0.1, 0.0)?)?;
    let revision = store.board_document(board)?.revision;
    let empty = store.board_spatial_page(board, revision, bounds(-19.0, -19.0, -18.0, -18.0), None, 256)?;
    assert_eq!(empty.scanned_candidates, 1);
    assert!(empty.nodes.is_empty());
    let center = store.board_spatial_page(board, revision, bounds(49.0, 49.0, 51.0, 51.0), None, 256)?;
    assert_eq!(center.nodes[0].id, diamond);
    assert_eq!(center.nodes[0].text.as_deref(), Some("Été 中文"));
    let visible = store.board_spatial_page(
        board,
        revision,
        bounds(900_000_000.03, -900_000_000.03, 900_000_000.05, -899_999_999.98),
        None,
        256,
    )?;
    assert_eq!(visible.nodes[0].id, far);
    let empty = store.board_spatial_page(
        board,
        revision,
        bounds(900_000_000.5, -900_000_000.0, 900_000_001.0, -899_999_999.0),
        None,
        256,
    )?;
    assert!(empty.nodes.is_empty());
    assert_eq!(empty.scanned_candidates, 0);
    let point = 700_000_000.0_f64 + 0.1;
    let page = store.board_spatial_page(board, revision, bounds(point, 0.05, point, 0.05), None, 256)?;
    assert_eq!(page.nodes.len(), 1);
    assert_eq!(page.nodes[0].id, edge);
    let global = store
        .board_spatial_extent(board, revision)?
        .bounds
        .ok_or("missing extent")?;
    assert_eq!(global.max_x.to_bits(), 900_000_000.125_f64.to_bits());
    assert_eq!(global.min_y.to_bits(), (-900_000_000.0_f64).to_bits());
    integrity(&store)
}
#[test]
fn movement_removal_undo_redo_and_failed_mutation_keep_index_atomic() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let id = note(&mut store, board, transform(10.0, 20.0, 30.0, 40.0, 0.0)?)?;
    let before = store.board_spatial_extent(board, 1)?.bounds;
    assert!(
        apply(
            &mut store,
            board,
            &BoardCommand::EditNodes {
                mutations: vec![
                    BoardNodeMutation::Transform {
                        id,
                        transform: transform(500.0, 500.0, 20.0, 20.0, 90.0)?
                    },
                    BoardNodeMutation::Remove {
                        id: BoardNodeId::new(Uuid::new_v4())?
                    },
                ]
            }
        )
        .is_err()
    );
    assert_eq!(store.board_spatial_extent(board, 1)?.bounds, before);
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Transform {
                id,
                transform: transform(500.0, 500.0, 20.0, 20.0, 90.0)?,
            }],
        },
    )?;
    assert_eq!(
        store
            .board_spatial_page(board, 2, bounds(0.0, 0.0, 100.0, 100.0), None, 256)?
            .nodes
            .len(),
        0
    );
    assert_eq!(
        store
            .board_spatial_page(board, 2, bounds(500.0, 500.0, 520.0, 520.0), None, 256)?
            .nodes[0]
            .id,
        id
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_spatial_extent(board, 3)?.bounds, before);
    apply(&mut store, board, &BoardCommand::Redo)?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id }],
        },
    )?;
    assert_eq!(store.board_spatial_extent(board, 5)?.bounds, None);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_spatial_extent(board, 6)?.bounds.is_some());
    apply(&mut store, board, &BoardCommand::SetDeleted { deleted: true })?;
    assert!(store.board_spatial_extent(board, 7).is_err());
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_spatial_extent(board, 8)?.bounds.is_some());
    integrity(&store)
}
#[test]
fn bounded_pages_cross_empty_candidate_batches_and_fence_cursor_reuse() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let other = document(&mut store)?;
    for _ in 0..5 {
        let mutations = (0..220)
            .map(|_| {
                Ok(BoardNodeMutation::AddNote {
                    id: BoardNodeId::new(Uuid::new_v4())?,
                    text: String::new(),
                    parent: None,
                    transform: transform(0.0, 0.0, 100.0, 100.0, 45.0)?,
                })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        apply(&mut store, board, &BoardCommand::EditNodes { mutations })?;
    }
    let target = note(&mut store, board, transform(-19.0, -19.0, 1.0, 1.0, 0.0)?)?;
    note(&mut store, other, transform(-19.0, -19.0, 1.0, 1.0, 0.0)?)?;
    let query = bounds(-19.0, -19.0, -18.0, -18.0);
    let page = store.board_spatial_page(board, 6, query, None, 256)?;
    assert_eq!(page.scanned_candidates, 1_024);
    assert!(page.nodes.is_empty());
    let cursor = page.next.ok_or("expected continuation")?;
    let page = store.board_spatial_page(board, 6, query, Some(&cursor), 256)?;
    assert_eq!(page.nodes.len(), 1);
    assert_eq!(page.nodes[0].id, target);
    assert!(page.next.is_none());
    assert!(
        store
            .board_spatial_page(other, 1, query, Some(&cursor), 1)
            .is_err()
    );
    assert!(
        store
            .board_spatial_page(board, 6, bounds(0.0, 0.0, 1.0, 1.0), Some(&cursor), 1)
            .is_err()
    );
    assert!(store.board_spatial_page(board, 6, query, None, 257).is_err());
    assert!(
        store
            .board_spatial_page(board, 6, bounds(f64::NAN, 0.0, 1.0, 1.0), None, 1)
            .is_err()
    );
    apply(
        &mut store,
        board,
        &BoardCommand::Rename {
            name: "Changed".into(),
        },
    )?;
    assert!(matches!(
        store.board_spatial_page(board, 6, query, Some(&cursor), 1),
        Err(CatalogError::BoardRevisionConflict)
    ));
    integrity(&store)
}
#[test]
fn complete_pagination_does_not_drop_or_duplicate_overlapping_nodes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let mut expected = std::collections::HashSet::new();
    for _ in 0..2 {
        let mut mutations = Vec::new();
        for _ in 0..220 {
            let id = BoardNodeId::new(Uuid::new_v4())?;
            expected.insert(id.uuid());
            mutations.push(BoardNodeMutation::AddNote {
                id,
                text: String::new(),
                parent: None,
                transform: transform(0.0, 0.0, 100.0, 100.0, 0.0)?,
            });
        }
        apply(&mut store, board, &BoardCommand::EditNodes { mutations })?;
    }
    let mut cursor = None;
    let mut found = std::collections::HashSet::new();
    loop {
        let page = store.board_spatial_page(board, 2, bounds(40.0, 40.0, 60.0, 60.0), cursor.as_ref(), 73)?;
        assert!(page.nodes.len() <= 73);
        for node in page.nodes {
            assert!(found.insert(node.id.uuid()));
        }
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(found, expected);
    integrity(&store)
}
#[test]
fn actual_schema_23_migration_rolls_back_then_backfills_and_reopens() -> TestResult {
    let temp = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(temp.path().join("catalog.sqlite3"));
    let mut store = crate::schema::open_fixture_at(&config, 23)?;
    assert_eq!(store.schema_version()?, 23);
    let board = document(&mut store)?;
    let id = note(&mut store, board, transform(-800.0, 700.0, 30.0, 40.0, 20.0)?)?;
    let removed = note(&mut store, board, transform(8_000.0, 7_000.0, 30.0, 40.0, 0.0)?)?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: removed }],
        },
    )?;
    let faulty = format!(
        "{}\nSELECT * FROM intentional_missing_table;",
        include_str!("../../migrations/0024_board_spatial_index.sql")
    );
    assert!(crate::schema::apply_migration(&mut store.connection, 24, &faulty).is_err());
    assert_eq!(store.schema_version()?, 23);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'board_spatial_%'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        0
    );
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
    let page = store.board_spatial_page(board, 3, bounds(-1_000.0, 600.0, -600.0, 900.0), None, 256)?;
    assert_eq!(page.nodes[0].id, id);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM board_spatial_entries", [], |r| r
                .get::<_, i64>(0))?,
        1
    );
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM board_spatial_entries", [], |r| r
                .get::<_, i64>(0))?,
        2
    );
    store
        .connection
        .execute("DELETE FROM boards WHERE id=?1", [board])?;
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM board_spatial_index", [], |r| r
                .get::<_, i64>(0))?,
        0
    );
    integrity(&store)
}
#[test]
fn plans_use_rtree_and_indexed_global_extrema() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    note(&mut store, board, transform(0.0, 0.0, 100.0, 100.0, 0.0)?)?;
    let plan = store
        .connection
        .prepare(&format!("EXPLAIN QUERY PLAN {CANDIDATES_SQL}"))?
        .query_map(params![1, 0.0, 100.0, 0.0, 100.0, 0, 1025], |r| {
            r.get::<_, String>(3)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    assert!(plan.iter().any(|p| p.contains("VIRTUAL TABLE INDEX")));
    for column in ["min_x", "max_x", "min_y", "max_y"] {
        let plan=store.connection.prepare(&format!("EXPLAIN QUERY PLAN SELECT {column} FROM board_spatial_entries WHERE spatial_board_id=1 ORDER BY {column} LIMIT 1"))?.query_map([],|r|r.get::<_,String>(3))?.collect::<Result<Vec<_>,_>>()?;
        assert!(
            plan.iter()
                .any(|p| p.contains(&format!("board_spatial_{column}_idx")))
        );
        assert!(!plan.iter().any(|p| p.contains("TEMP B-TREE")));
    }
    Ok(())
}
