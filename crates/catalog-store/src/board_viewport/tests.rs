use super::*;
use crate::{
    AssetLocationRecord, AssetRecord, BoardCommand, BoardNodeId, BoardNodeMutation, BoardTransform,
    CanvasRect, RootRecord,
};
type TestResult = Result<(), Box<dyn std::error::Error>>;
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
fn transform(x: f64, y: f64) -> Result<BoardTransform, CatalogError> {
    Ok(BoardTransform {
        rect: CanvasRect::new(x, y, 10.0, 10.0)?,
        rotation_degrees: 0.0,
        crop: None,
    })
}
fn bounds() -> BoardSpatialBounds {
    BoardSpatialBounds {
        min_x: -100.0,
        max_x: 100.0,
        min_y: -100.0,
        max_y: 100.0,
    }
}
#[test]
fn repeated_media_bindings_are_native_path_free_and_missing_occurrences_keep_geometry() -> TestResult {
    let temp = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = Uuid::new_v4();
    let asset = Uuid::new_v4();
    let board = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root,
        path: temp.path().canonicalize()?,
        volume_id: None,
        created_at: 1,
    })?;
    store.upsert_asset(&AssetRecord {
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
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: asset,
        root_id: root,
        relative_path: "private-source/image.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    let location: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE root_id=?1",
        [root],
        |r| r.get(0),
    )?;
    store.create_board_document(board, "Independent", 1)?;
    let first = BoardNodeId::new(Uuid::new_v4())?;
    let second = BoardNodeId::new(Uuid::new_v4())?;
    edit(
        &mut store,
        board,
        vec![
            BoardNodeMutation::AddAsset {
                id: first,
                asset_id: asset,
                location_key: location,
                parent: None,
                transform: transform(0.0, 0.0)?,
            },
            BoardNodeMutation::AddAsset {
                id: second,
                asset_id: asset,
                location_key: location,
                parent: None,
                transform: transform(20.0, 0.0)?,
            },
        ],
    )?;
    let revision = store.board_document(board)?.revision;
    let page = store.board_viewport_page(board, revision, bounds(), None, 256)?;
    assert_eq!(page.nodes.len(), 2);
    assert_eq!(page.nodes[0].resource, page.nodes[1].resource);
    let binding = page.nodes[0].resource.as_ref().ok_or("missing binding")?;
    assert_eq!(binding.root_id, root);
    assert_eq!(binding.asset_id, asset);
    assert_eq!(binding.location_key, location);
    assert!(!format!("{binding:?}").contains("private-source"));
    store
        .connection
        .execute("DELETE FROM roots WHERE id=?1", [root])?;
    let page = store.board_viewport_page(board, revision, bounds(), None, 256)?;
    assert_eq!(page.nodes.len(), 2);
    assert!(page.nodes.iter().all(|n| n.resource.is_none()));
    assert!(
        page.nodes
            .iter()
            .any(|n| n.node.id == second && n.node.transform.rect.x.to_bits() == 20.0_f64.to_bits())
    );
    Ok(())
}
#[test]
fn collapsed_ancestors_hide_children_without_losing_cursor_progress() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Groups", 1)?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    let child = BoardNodeId::new(Uuid::new_v4())?;
    let visible = BoardNodeId::new(Uuid::new_v4())?;
    edit(
        &mut store,
        board,
        vec![
            BoardNodeMutation::AddGroup {
                id: group,
                parent: None,
                transform: transform(-1000.0, 0.0)?,
            },
            BoardNodeMutation::AddNote {
                id: child,
                parent: Some(group),
                transform: transform(0.0, 0.0)?,
                text: "Hidden".into(),
            },
            BoardNodeMutation::AddNote {
                id: visible,
                parent: None,
                transform: transform(20.0, 0.0)?,
                text: "Visible".into(),
            },
            BoardNodeMutation::SetFlags {
                id: group,
                locked: false,
                collapsed: true,
            },
        ],
    )?;
    let revision = store.board_document(board)?.revision;
    let first = store.board_viewport_page(board, revision, bounds(), None, 1)?;
    assert!(first.nodes.is_empty());
    assert!(first.next.is_some());
    let next = store.board_viewport_page(board, revision, bounds(), first.next.as_ref(), 1)?;
    assert_eq!(next.nodes[0].node.id, visible);
    edit(
        &mut store,
        board,
        vec![BoardNodeMutation::SetFlags {
            id: group,
            locked: false,
            collapsed: false,
        }],
    )?;
    let page = store.board_viewport_page(board, revision + 1, bounds(), None, 256)?;
    assert_eq!(page.nodes.len(), 2);
    assert!(
        store
            .board_viewport_page(board, revision, bounds(), None, 256)
            .is_err()
    );
    Ok(())
}
#[test]
fn stale_or_deleted_document_fence_never_calls_installation() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Fence", 1)?;
    let mut calls = 0;
    store.with_board_revision(board, 0, || {
        calls += 1;
    })?;
    store.rename_board_document(board, 0, "Renamed", 2)?;
    assert!(
        store
            .with_board_revision(board, 0, || {
                calls += 1;
            })
            .is_err()
    );
    assert_eq!(calls, 1);
    store.set_board_document_deleted(board, 1, true, 3)?;
    assert!(
        store
            .with_board_revision(board, 2, || {
                calls += 1;
            })
            .is_err()
    );
    assert_eq!(calls, 1);
    assert!(store.board_viewport_document(board, 2).is_err());
    Ok(())
}
