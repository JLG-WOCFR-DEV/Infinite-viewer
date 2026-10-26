use super::*;
use crate::{BoardCommand, BoardNodeMutation};

type TestResult = Result<(), Box<dyn std::error::Error>>;
fn document(store: &mut CatalogStore) -> Result<Uuid, CatalogError> {
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Marquee".into(),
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
fn bounds(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> BoardSpatialBounds {
    BoardSpatialBounds {
        min_x,
        max_x,
        min_y,
        max_y,
    }
}
fn edit(
    store: &mut CatalogStore,
    board: Uuid,
    mutations: Vec<BoardNodeMutation>,
) -> Result<(), CatalogError> {
    let revision = store.board_document(board)?.revision;
    store.apply_board_operation(
        board,
        revision,
        Uuid::new_v4(),
        &BoardCommand::EditNodes { mutations },
        1,
    )?;
    Ok(())
}
fn note(
    store: &mut CatalogStore,
    board: Uuid,
    transform: BoardTransform,
) -> Result<BoardNodeId, CatalogError> {
    let id = BoardNodeId::new(Uuid::new_v4())?;
    edit(
        store,
        board,
        vec![BoardNodeMutation::AddNote {
            id,
            text: "Synthetic note".into(),
            parent: None,
            transform,
        }],
    )?;
    Ok(id)
}
fn select(
    store: &mut CatalogStore,
    board: Uuid,
    region: BoardSpatialBounds,
    base: &BoardSelectionToken,
    mode: BoardMarqueeMode,
) -> Result<BoardMarqueeSelection, CatalogError> {
    let revision = store.board_document(board)?.revision;
    store.board_marquee_selection(board, revision, region, base, mode)
}

#[test]
fn marquee_selects_beyond_residency_without_writing_document_or_history() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = crate::CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let board = document(&mut store)?;
    let foreign_board = document(&mut store)?;
    let mut ids = Vec::new();
    for batch in 0..6_u32 {
        let mut mutations = Vec::new();
        for index in 0..256_u32 {
            let id = BoardNodeId::new(Uuid::new_v4())?;
            ids.push(id);
            mutations.push(BoardNodeMutation::AddNote {
                id,
                text: "Synthetic note".into(),
                parent: None,
                transform: transform(f64::from(batch * 256 + index) * 20.0, 0.0, 10.0, 10.0, 0.0)?,
            });
        }
        edit(&mut store, board, mutations)?;
    }
    let foreign = note(&mut store, foreign_board, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let distant = note(&mut store, board, transform(1_000_000.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let revision = store.board_document(board)?.revision;
    let history = store.board_history_status(board)?;
    let writes = store.connection.total_changes();
    let result = select(
        &mut store,
        board,
        bounds(-1.0, -1.0, 40_000.0, 20.0),
        &BoardSelectionToken::default(),
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(result.snapshot.count, 1536);
    assert!(ids.iter().all(|id| result.token.contains(*id)));
    assert!(!result.token.contains(foreign) && !result.token.contains(distant));
    assert_eq!(result.snapshot.revision, revision);
    assert_eq!(store.connection.total_changes(), writes);
    assert_eq!(store.board_document(board)?.revision, revision);
    let after = store.board_history_status(board)?;
    assert_eq!(
        (after.undo_count, after.redo_count),
        (history.undo_count, history.redo_count)
    );
    drop(store);
    let mut reopened = CatalogStore::open(&config)?;
    assert_eq!(
        reopened
            .board_selection_snapshot(board, revision, &result.token)?
            .count,
        1536
    );
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn marquee_rejects_rotated_and_far_world_false_positives_but_includes_edges() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let diamond = note(&mut store, board, transform(0.0, 0.0, 100.0, 100.0, 45.0)?)?;
    let far = note(
        &mut store,
        board,
        transform(900_000_000.0, -900_000_000.0, 0.125, 0.125, 0.0)?,
    )?;
    let edge = note(&mut store, board, transform(700_000_000.0, 0.0, 0.1, 0.1, 0.0)?)?;
    let empty = BoardSelectionToken::default();
    let miss = select(
        &mut store,
        board,
        bounds(-19.0, -19.0, -18.0, -18.0),
        &empty,
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(miss.snapshot.count, 0);
    let hit = select(
        &mut store,
        board,
        bounds(49.0, 49.0, 51.0, 51.0),
        &empty,
        BoardMarqueeMode::Replace,
    )?;
    assert!(hit.token.contains(diamond));
    let far_hit = select(
        &mut store,
        board,
        bounds(900_000_000.03, -900_000_000.03, 900_000_000.05, -899_999_999.98),
        &empty,
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(far_hit.snapshot.count, 1);
    assert!(far_hit.token.contains(far));
    assert_eq!(
        select(
            &mut store,
            board,
            bounds(900_000_000.5, -900_000_000.0, 900_000_001.0, -899_999_999.0),
            &empty,
            BoardMarqueeMode::Replace
        )?
        .snapshot
        .count,
        0
    );
    let point = 700_000_000.0_f64 + 0.1;
    let touch = select(
        &mut store,
        board,
        bounds(point, 0.05, point, 0.05),
        &empty,
        BoardMarqueeMode::Replace,
    )?;
    assert!(touch.token.contains(edge));
    Ok(())
}

#[test]
fn marquee_replace_add_toggle_and_all_exclusions_keep_input_immutable() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let a = note(&mut store, board, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let b = note(&mut store, board, transform(100.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let c = note(&mut store, board, transform(200.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let mut base = BoardSelectionToken::default();
    base.point(Some(a), true)?;
    base.point(Some(c), true)?;
    let original = base.clone();
    let middle = bounds(99.0, -1.0, 111.0, 11.0);
    let replaced = select(&mut store, board, middle, &base, BoardMarqueeMode::Replace)?;
    assert_eq!(replaced.snapshot.count, 1);
    assert!(replaced.token.contains(b));
    let added = select(&mut store, board, middle, &base, BoardMarqueeMode::Add)?;
    assert_eq!(added.snapshot.count, 3);
    let toggled = select(
        &mut store,
        board,
        bounds(-1.0, -1.0, 11.0, 11.0),
        &base,
        BoardMarqueeMode::Toggle,
    )?;
    assert_eq!(toggled.snapshot.count, 1);
    assert!(!toggled.token.contains(a) && toggled.token.contains(c));
    let mut except = BoardSelectionToken::all();
    except.point(Some(b), true)?;
    let restored = select(&mut store, board, middle, &except, BoardMarqueeMode::Add)?;
    assert!(restored.token.all_without_exceptions());
    assert_eq!(restored.snapshot.count, 3);
    let none = select(
        &mut store,
        board,
        bounds(-1.0, -1.0, 300.0, 20.0),
        &BoardSelectionToken::all(),
        BoardMarqueeMode::Toggle,
    )?;
    assert_eq!(none.snapshot.count, 0);
    for mode in [BoardMarqueeMode::Add, BoardMarqueeMode::Toggle] {
        assert_eq!(
            select(&mut store, board, bounds(500.0, 0.0, 600.0, 10.0), &base, mode)?.token,
            base
        );
    }
    assert_eq!(base, original);
    edit(&mut store, board, vec![BoardNodeMutation::Remove { id: a }])?;
    let retained = select(&mut store, board, middle, &base, BoardMarqueeMode::Add)?;
    assert!(retained.token.contains(a));
    assert_eq!(retained.snapshot.count, 2);
    let revision = store.board_document(board)?.revision;
    store.apply_board_operation(board, revision, Uuid::new_v4(), &BoardCommand::Undo, 1)?;
    let revision = store.board_document(board)?.revision;
    assert_eq!(
        store
            .board_selection_snapshot(board, revision, &retained.token)?
            .count,
        3
    );
    Ok(())
}

#[test]
fn marquee_hides_collapsed_descendants_but_selects_locked_nodes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    edit(
        &mut store,
        board,
        vec![
            BoardNodeMutation::AddGroup {
                id: group,
                parent: None,
                transform: transform(0.0, 0.0, 100.0, 100.0, 0.0)?,
            },
            BoardNodeMutation::AddNote {
                id: child,
                parent: Some(group),
                text: "Hidden note".into(),
                transform: transform(10.0, 10.0, 10.0, 10.0, 0.0)?,
            },
            BoardNodeMutation::SetFlags {
                id: group,
                locked: true,
                collapsed: true,
            },
        ],
    )?;
    let region = bounds(-1.0, -1.0, 101.0, 101.0);
    let collapsed = select(
        &mut store,
        board,
        region,
        &BoardSelectionToken::default(),
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(collapsed.snapshot.count, 1);
    assert!(collapsed.token.contains(group) && !collapsed.token.contains(child));
    edit(
        &mut store,
        board,
        vec![BoardNodeMutation::SetFlags {
            id: group,
            locked: true,
            collapsed: false,
        }],
    )?;
    assert_eq!(
        select(
            &mut store,
            board,
            region,
            &BoardSelectionToken::default(),
            BoardMarqueeMode::Replace
        )?
        .snapshot
        .count,
        2
    );
    Ok(())
}

#[test]
fn marquee_rejects_stale_deleted_invalid_and_foreign_retained_selection() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let foreign = document(&mut store)?;
    let foreign_node = note(&mut store, foreign, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let _local = note(&mut store, board, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let region = bounds(-1.0, -1.0, 20.0, 20.0);
    let empty = BoardSelectionToken::default();
    assert!(
        store
            .board_marquee_selection(board, 0, region, &empty, BoardMarqueeMode::Replace)
            .is_err()
    );
    for invalid in [
        bounds(2.0, 0.0, 1.0, 1.0),
        bounds(f64::NAN, 0.0, 1.0, 1.0),
        bounds(0.0, 0.0, f64::INFINITY, 1.0),
        bounds(0.0, 0.0, 1.0e16, 1.0),
    ] {
        assert!(select(&mut store, board, invalid, &empty, BoardMarqueeMode::Replace).is_err());
    }
    let mut base = BoardSelectionToken::default();
    base.point(Some(foreign_node), true)?;
    for mode in [BoardMarqueeMode::Add, BoardMarqueeMode::Toggle] {
        assert!(select(&mut store, board, region, &base, mode).is_err());
        assert!(base.contains(foreign_node));
    }
    let revision = store.board_document(board)?.revision;
    store.apply_board_operation(
        board,
        revision,
        Uuid::new_v4(),
        &BoardCommand::SetDeleted { deleted: true },
        1,
    )?;
    assert!(select(&mut store, board, region, &empty, BoardMarqueeMode::Replace).is_err());
    Ok(())
}

#[test]
fn marquee_keeps_duplicate_occurrences_distinct_when_the_source_disappears() -> TestResult {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = Uuid::new_v4();
    let asset = Uuid::new_v4();
    store.upsert_root(&crate::RootRecord {
        id: root,
        path: directory.path().to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    store.upsert_asset(&crate::AssetRecord {
        id: asset,
        content_hash: None,
        media_type: "image/png".into(),
        width: Some(400),
        height: Some(200),
        captured_at: None,
        rating: 0,
        favorite: false,
        label: None,
        missing: false,
        geometry_revision: 0,
        created_at: 1,
        updated_at: 1,
    })?;
    store.upsert_asset_location(&crate::AssetLocationRecord {
        asset_id: asset,
        root_id: root,
        relative_path: "synthetic.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    let location: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE root_id=?1",
        [root],
        |row| row.get(0),
    )?;
    let board = document(&mut store)?;
    let first = BoardNodeId::new(Uuid::new_v4())?;
    let second = BoardNodeId::new(Uuid::new_v4())?;
    store.add_board_asset_node(
        board,
        0,
        first,
        (asset, location),
        CanvasRect::new(0.0, 0.0, 10.0, 10.0)?,
        1,
    )?;
    store.add_board_asset_node(
        board,
        1,
        second,
        (asset, location),
        CanvasRect::new(100.0, 0.0, 10.0, 10.0)?,
        1,
    )?;
    let empty = BoardSelectionToken::default();
    let region = bounds(-1.0, -1.0, 200.0, 20.0);
    let before = select(&mut store, board, region, &empty, BoardMarqueeMode::Replace)?;
    assert_eq!(before.snapshot.count, 2);
    assert!(before.token.contains(first) && before.token.contains(second));
    store
        .connection
        .execute("DELETE FROM asset_locations WHERE location_id=?1", [location])?;
    store
        .connection
        .execute("DELETE FROM assets WHERE id=?1", [asset])?;
    assert!(
        store
            .board_asset_nodes(board, None, 10)?
            .nodes
            .iter()
            .all(|node| node.missing)
    );
    let after = select(&mut store, board, region, &empty, BoardMarqueeMode::Replace)?;
    assert_eq!(after.token, before.token);
    assert_eq!(after.snapshot.count, 2);
    assert_eq!(after.snapshot.bounds, before.snapshot.bounds);
    let only_second = select(
        &mut store,
        board,
        bounds(99.0, -1.0, 111.0, 11.0),
        &empty,
        BoardMarqueeMode::Replace,
    )?;
    assert_eq!(only_second.snapshot.count, 1);
    assert!(!only_second.token.contains(first) && only_second.token.contains(second));
    store.quick_check()?;
    Ok(())
}

#[test]
fn marquee_rejects_invalid_tokens_and_malformed_parent_without_writes() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = document(&mut store)?;
    let parent = note(&mut store, board, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let child = note(&mut store, board, transform(0.0, 0.0, 10.0, 10.0, 0.0)?)?;
    let region = bounds(-1.0, -1.0, 20.0, 20.0);
    let oversized: BoardSelectionToken = serde_json::from_value(serde_json::json!({
        "all": false,
        "exceptions": (1..=100_001_u128).map(Uuid::from_u128).collect::<Vec<_>>()
    }))?;
    let nil: BoardSelectionToken = serde_json::from_value(serde_json::json!({
        "all": false, "exceptions": [Uuid::nil()]
    }))?;
    let writes = store.connection.total_changes();
    for token in [oversized, nil] {
        for mode in [
            BoardMarqueeMode::Replace,
            BoardMarqueeMode::Add,
            BoardMarqueeMode::Toggle,
        ] {
            assert!(matches!(
                select(&mut store, board, region, &token, mode),
                Err(CatalogError::BoardOperationLimit)
            ));
        }
    }
    assert_eq!(store.connection.total_changes(), writes);
    // Simulate a malformed stored hierarchy: a note cannot parent another occurrence.
    store.connection.execute(
        "UPDATE board_nodes SET parent_id=?1 WHERE id=?2",
        params![parent.uuid(), child.uuid()],
    )?;
    let writes = store.connection.total_changes();
    assert!(
        select(
            &mut store,
            board,
            region,
            &BoardSelectionToken::default(),
            BoardMarqueeMode::Replace
        )
        .is_err()
    );
    assert_eq!(store.connection.total_changes(), writes);
    Ok(())
}
