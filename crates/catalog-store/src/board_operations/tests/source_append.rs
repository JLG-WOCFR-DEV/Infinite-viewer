use super::{TestResult, apply, document, presence::persistent_state};
use crate::{
    AssetLocationRecord, BoardCommand, BrowseClassificationFilter, BrowseSort, CatalogError, CatalogStore,
    CatalogStoreConfig, RootRecord, SourceQueryLayout,
};
use rusqlite::params;
use serde_json::json;
use uuid::Uuid;

fn library_command(root: Uuid, ids: &[Uuid]) -> Result<BoardCommand, serde_json::Error> {
    serde_json::from_value(json!({"AppendSourceSelection": {"source": {
        "kind": "library", "rootId": root, "locationIds": ids
    }}}))
}

fn source_rows(
    store: &CatalogStore,
    path: &std::path::Path,
    count: u32,
) -> Result<(Uuid, Vec<Uuid>), Box<dyn std::error::Error>> {
    let root = Uuid::new_v4();
    let tx = store.connection.unchecked_transaction()?;
    store.upsert_root(&RootRecord {
        id: root,
        path: path.to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    // Synthetic catalogue setup uses prepared inserts; it does not measure the scanner API.
    {
        let mut insert_asset = tx.prepare("INSERT INTO assets(id,media_type,width,height,captured_at,rating,favorite,label,missing,geometry_revision,created_at,updated_at) VALUES (?1,'image/png',400,200,?2,5,1,'yellow',0,0,1,1)")?;
        let mut insert_location = tx.prepare("INSERT INTO asset_locations(location_id,asset_id,root_id,relative_path,relative_path_key,relative_path_display,path_key_verified,byte_size,modified_at,last_seen_at,asset_id_search) VALUES (?1,?2,?3,?4,?5,?4,1,100,1,1,?6)")?;
        for index in 0..count {
            let asset_id = Uuid::new_v4();
            let path = format!("image-{index:06}.png");
            let key = atlas_native_path_key::NativePathKey::from_relative_path(std::path::Path::new(&path))?;
            insert_asset.execute(params![asset_id, i64::from(index)])?;
            insert_location.execute(params![
                Uuid::new_v4(),
                asset_id,
                root,
                path,
                key.as_blob(),
                asset_id.to_string()
            ])?;
        }
    }
    tx.commit()?;
    let mut statement = store
        .connection
        .prepare("SELECT location_id FROM asset_locations WHERE root_id=?1 ORDER BY relative_path")?;
    let rows = statement
        .query_map([root], |row| row.get(0))?
        .collect::<Result<Vec<Uuid>, _>>()?;
    Ok((root, rows))
}

fn locations(store: &CatalogStore, board: Uuid) -> Result<Vec<Uuid>, crate::CatalogError> {
    let mut statement = store
        .connection
        .prepare("SELECT location_id FROM board_nodes WHERE board_id=?1 AND present=1 ORDER BY z_order,id")?;
    Ok(statement
        .query_map([board], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

fn query_layout(store: &mut CatalogStore, roots: &[Uuid]) -> Result<SourceQueryLayout, CatalogError> {
    store.choose_sources(
        &roots
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, format!("Source {index}")))
            .collect::<Vec<_>>(),
        1,
    )?;
    let query = store.create_source_query(roots, 1)?;
    store.source_query_layout(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
    )
}

fn query_command(
    query: Uuid,
    revision: u64,
    ids: &[Uuid],
    filter: &BrowseClassificationFilter,
) -> Result<BoardCommand, serde_json::Error> {
    serde_json::from_value(json!({"AppendSourceSelection": {"source": {
        "kind": "query", "queryId": query, "expectedRevision": revision, "itemIds": ids,
        "filter": filter, "sort": BrowseSort::default()
    }}}))
}

type Occurrence = (Uuid, Option<Uuid>, [f64; 4], i64);
fn occurrences(store: &CatalogStore, board: Uuid) -> Result<Vec<Occurrence>, CatalogError> {
    let mut statement = store.connection.prepare("SELECT id,location_id,x,y,width,height,z_order FROM board_nodes WHERE board_id=?1 AND present=1 ORDER BY z_order,id")?;
    Ok(statement
        .query_map([board], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?],
                row.get(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

#[test]
fn source_append_library_resolves_all_300_in_selection_order_with_one_history_entry() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, mut ids) = source_rows(&store, folder.path(), 300)?;
    ids.reverse();
    let board = document(&mut store)?;
    let command = library_command(root, &ids)?;
    apply(&mut store, board, &command)?;
    assert_eq!(locations(&store, board)?, ids);
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    let (kind, source_count): (String, i64) = store.connection.query_row(
        "SELECT json_extract(h.before_json,'$.kind'),(SELECT COUNT(*) FROM board_node_sources s JOIN board_nodes n ON n.id=s.node_id WHERE n.board_id=?1) FROM board_history h WHERE h.board_id=?1",
        [board], |row| Ok((row.get(0)?,row.get(1)?)),
    )?;
    assert_eq!(kind, "presence-v1");
    assert_eq!(source_count, 300);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(locations(&store, board)?.is_empty());
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(locations(&store, board)?, ids);
    let foreign: i64 = store.connection.query_row("SELECT COUNT(*) FROM board_nodes WHERE board_id=?1 AND id IN (SELECT location_id FROM asset_locations)", params![board], |row| row.get(0))?;
    assert_eq!(
        foreign, 0,
        "the native command creates independent occurrence IDs"
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_query_resolves_5001_across_sources_and_preserves_occurrences_after_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let (first, _) = source_rows(&store, &folder.path().join("first"), 2_501)?;
    let (second, _) = source_rows(&store, &folder.path().join("second"), 2_500)?;
    let mut layout = query_layout(&mut store, &[first, second])?;
    assert_eq!(layout.items.len(), 5_001);
    layout.items.reverse();
    layout.items.rotate_left(137);
    let ids = layout.items.iter().map(|item| item.item_id).collect::<Vec<_>>();
    let expected = layout
        .items
        .iter()
        .map(|item| item.asset.location_key)
        .collect::<Vec<_>>();
    let board = document(&mut store)?;
    let command = query_command(
        layout.query_id,
        layout.revision,
        &ids,
        &BrowseClassificationFilter::default(),
    )?;
    apply(&mut store, board, &command)?;
    assert_eq!(locations(&store, board)?, expected);
    assert_eq!(store.board_history_status(board)?.undo_count, 1);
    let nodes = occurrences(&store, board)?;
    assert_eq!(nodes.len(), 5_001);
    for pair in nodes.windows(2) {
        let before = pair[0].2;
        let after = pair[1].2;
        assert!(after[0] >= before[0] + before[2] || after[1] >= before[1] + before[3]);
    }
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(occurrences(&store, board)?.is_empty());
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(occurrences(&store, board)?, nodes);
    apply(&mut store, board, &BoardCommand::Undo)?;
    store
        .connection
        .execute("DELETE FROM roots WHERE id=?1", [first])?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    let restored = occurrences(&store, board)?;
    for (old, new) in nodes.iter().zip(&restored) {
        assert_eq!((old.0, old.2, old.3), (new.0, new.2, new.3));
    }
    assert_eq!(restored.iter().filter(|node| node.1.is_none()).count(), 2_501);
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_50000_twice_counts_hidden_records_and_rejects_a_full_empty_board() -> TestResult {
    let started = std::time::Instant::now();
    let cpu_started = cpu_time::ThreadTime::now();
    let phase = |name: &str| {
        eprintln!(
            "IV_APPEND_50K_PHASE {}",
            json!({"phase": name, "elapsedMs": started.elapsed().as_secs_f64() * 1000.0,
                "threadCpuMs": cpu_started.elapsed().as_secs_f64() * 1000.0})
        );
    };
    phase("open-catalogue");
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    phase("seed-50000");
    let (root, mut ids) = source_rows(&store, folder.path(), 50_000)?;
    phase("materialize-query");
    let layout = query_layout(&mut store, &[root])?;
    phase("prepare-selection");
    let query_ids = layout
        .items
        .iter()
        .rev()
        .map(|item| item.item_id)
        .collect::<Vec<_>>();
    ids.reverse();
    phase("create-document");
    let board = document(&mut store)?;
    phase("prepare-command");
    let command = library_command(root, &ids)?;
    phase("append-query-50000");
    apply(
        &mut store,
        board,
        &query_command(
            layout.query_id,
            layout.revision,
            &query_ids,
            &BrowseClassificationFilter::default(),
        )?,
    )?;
    phase("check-query-order");
    assert_eq!(locations(&store, board)?, ids);
    phase("read-query-identities");
    let first_ids = occurrences(&store, board)?
        .iter()
        .map(|node| node.0)
        .collect::<std::collections::HashSet<_>>();
    phase("undo-query-50000");
    apply(&mut store, board, &BoardCommand::Undo)?;
    phase("append-library-50000");
    apply(&mut store, board, &command)?;
    phase("check-library-order");
    assert_eq!(locations(&store, board)?, ids);
    phase("check-library-identities");
    assert!(
        occurrences(&store, board)?
            .iter()
            .all(|node| !first_ids.contains(&node.0))
    );
    phase("undo-library-50000");
    apply(&mut store, board, &BoardCommand::Undo)?;
    phase("check-capacity-status");
    assert_eq!(store.board_document_status(board)?.2, 0);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE board_id=?1",
            [board],
            |row| row.get::<_, i64>(0)
        )?,
        100_000
    );
    phase("snapshot-before-rejection");
    let state = persistent_state(&store)?;
    phase("reject-over-capacity");
    assert!(matches!(
        apply(&mut store, board, &library_command(root, &ids[..1])?),
        Err(CatalogError::BoardCapacityExceeded)
    ));
    phase("snapshot-after-rejection");
    assert_eq!(persistent_state(&store)?, state);
    phase("check-history-status");
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    phase("quick-check");
    store.quick_check()?;
    phase("complete");
    Ok(())
}

#[test]
fn source_append_rejects_invalid_or_unavailable_last_identity_without_partial_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, ids) = source_rows(&store, folder.path(), 3)?;
    let (other_root, foreign) = source_rows(&store, &folder.path().join("foreign"), 1)?;
    let board = document(&mut store)?;
    for (owner, selection) in [
        (root, vec![]),
        (root, vec![ids[0], ids[0]]),
        (root, vec![ids[0], Uuid::nil()]),
        (root, vec![ids[0], Uuid::new_v4()]),
        (root, vec![ids[0], foreign[0]]),
        (other_root, ids.clone()),
        (Uuid::nil(), ids.clone()),
        (root, (0..50_001).map(|_| Uuid::new_v4()).collect()),
    ] {
        let state = persistent_state(&store)?;
        assert!(apply(&mut store, board, &library_command(owner, &selection)?).is_err());
        assert_eq!(persistent_state(&store)?, state);
    }
    let original_location_key: Vec<u8> = store.connection.query_row(
        "SELECT relative_path_key FROM asset_locations WHERE location_id=?1",
        [ids[2]],
        |row| row.get(0),
    )?;
    let original_root_key: Vec<u8> =
        store
            .connection
            .query_row("SELECT path_key FROM roots WHERE id=?1", [root], |row| row.get(0))?;
    for sql in [
        "UPDATE asset_locations SET file_action_missing=1 WHERE location_id=?1",
        "UPDATE asset_locations SET path_key_verified=0,relative_path_key=NULL WHERE location_id=?1",
        "UPDATE assets SET missing=1 WHERE id=(SELECT asset_id FROM asset_locations WHERE location_id=?1)",
        "UPDATE roots SET path_key_verified=0,path_key=NULL WHERE id=(SELECT root_id FROM asset_locations WHERE location_id=?1)",
    ] {
        store.connection.execute(sql, [ids[2]])?;
        let state = persistent_state(&store)?;
        assert!(matches!(
            apply(&mut store, board, &library_command(root, &ids)?),
            Err(CatalogError::AssetLocationNotFound)
        ));
        assert_eq!(persistent_state(&store)?, state);
        store.connection.execute(
            "UPDATE asset_locations SET file_action_missing=0,path_key_verified=1,relative_path_key=?2 WHERE location_id=?1",
            params![ids[2],original_location_key],
        )?;
        store.connection.execute("UPDATE assets SET missing=0", [])?;
        store.connection.execute(
            "UPDATE roots SET path_key_verified=1,path_key=?2 WHERE id=?1",
            params![root, original_root_key],
        )?;
    }
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_query_rejects_stale_revision_depth_filters_and_foreign_display_ids() -> TestResult {
    use atlas_library_scanner::ScanDepth;
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, ids) = source_rows(&store, folder.path(), 3)?;
    let asset: Uuid = store.connection.query_row(
        "SELECT asset_id FROM asset_locations WHERE location_id=?1",
        [ids[2]],
        |row| row.get(0),
    )?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: asset,
        root_id: root,
        relative_path: "nested/deep.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    store.set_preferred_scan_depth(root, ScanDepth::Recursive)?;
    let layout = query_layout(&mut store, &[root])?;
    let selected = layout.items.iter().map(|item| item.item_id).collect::<Vec<_>>();
    assert_eq!(selected.len(), 4);
    let board = document(&mut store)?;
    let default = BrowseClassificationFilter::default();
    let captured_command = query_command(layout.query_id, layout.revision, &selected, &default)?;
    store.set_preferred_scan_depth(root, ScanDepth::Direct)?;
    let state = persistent_state(&store)?;
    assert!(matches!(
        apply(&mut store, board, &captured_command),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    let revision = store.source_query(layout.query_id)?.revision;
    assert!(matches!(
        apply(
            &mut store,
            board,
            &query_command(layout.query_id, revision, &selected, &default)?
        ),
        Err(CatalogError::SourceQueryItemNotFound { .. })
    ));
    assert_eq!(persistent_state(&store)?, state);
    let other = query_layout(&mut store, &[root])?;
    let foreign = [selected[0], other.items[0].item_id];
    let state = persistent_state(&store)?;
    assert!(matches!(
        apply(
            &mut store,
            board,
            &query_command(layout.query_id, revision, &foreign, &default)?
        ),
        Err(CatalogError::SourceQueryItemNotFound { .. })
    ));
    assert_eq!(persistent_state(&store)?, state);
    let flat = layout
        .items
        .iter()
        .filter(|item| ids.contains(&item.asset.location_key))
        .map(|item| item.item_id)
        .collect::<Vec<_>>();
    let filter = BrowseClassificationFilter {
        minimum_rating: Some(5),
        favorite_only: true,
        label: Some("yellow".into()),
    };
    for sql in [
        "UPDATE assets SET rating=1 WHERE id=?1",
        "UPDATE assets SET favorite=0 WHERE id=?1",
        "UPDATE assets SET label='red' WHERE id=?1",
    ] {
        store.connection.execute(sql, [asset])?;
        let revision = store.source_query(layout.query_id)?.revision;
        let state = persistent_state(&store)?;
        assert!(matches!(
            apply(
                &mut store,
                board,
                &query_command(layout.query_id, revision, &flat, &filter)?
            ),
            Err(CatalogError::SourceQueryItemNotFound { .. })
        ));
        assert_eq!(persistent_state(&store)?, state);
        store.connection.execute(
            "UPDATE assets SET rating=5,favorite=1,label='yellow' WHERE id=?1",
            [asset],
        )?;
    }
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_query_uses_the_current_canonical_representative_without_page_rebinding() -> TestResult {
    use atlas_library_scanner::ScanDepth;
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (parent, _) = source_rows(&store, folder.path(), 0)?;
    let (child, child_ids) = source_rows(&store, &folder.path().join("sub"), 1)?;
    let asset: Uuid = store.connection.query_row(
        "SELECT asset_id FROM asset_locations WHERE location_id=?1",
        [child_ids[0]],
        |row| row.get(0),
    )?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: asset,
        root_id: parent,
        relative_path: "sub/image-000000.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    store.set_preferred_scan_depth(parent, ScanDepth::Recursive)?;
    let layout = query_layout(&mut store, &[parent, child])?;
    assert_eq!(layout.items.len(), 1);
    assert_eq!(layout.items[0].root_id, parent);
    store.remove_chosen_source(parent, 2)?;
    let revision = store.source_query(layout.query_id)?.revision;
    let board = document(&mut store)?;
    apply(
        &mut store,
        board,
        &query_command(
            layout.query_id,
            revision,
            &[layout.items[0].item_id],
            &BrowseClassificationFilter::default(),
        )?,
    )?;
    assert_eq!(locations(&store, board)?, child_ids);
    let root: Uuid = store.connection.query_row("SELECT original_root_id FROM board_node_sources s JOIN board_nodes n ON n.id=s.node_id WHERE n.board_id=?1", [board], |row| row.get(0))?;
    assert_eq!(root, child);
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_query_keeps_location_identity_during_a_path_swap_before_page_refresh() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, ids) = source_rows(&store, folder.path(), 2)?;
    let layout = query_layout(&mut store, &[root])?;
    let selected = layout.items.iter().map(|item| item.item_id).collect::<Vec<_>>();
    for (location, path) in [
        (ids[0], "staging.png"),
        (ids[1], "image-000000.png"),
        (ids[0], "image-000001.png"),
    ] {
        let key = atlas_native_path_key::NativePathKey::from_relative_path(std::path::Path::new(path))?;
        store.connection.execute("UPDATE asset_locations SET relative_path=?2,relative_path_display=?2,relative_path_key=?3 WHERE location_id=?1", params![location,path,key.as_blob()])?;
    }
    let revision = store.source_query(layout.query_id)?.revision;
    let board = document(&mut store)?;
    apply(
        &mut store,
        board,
        &query_command(
            layout.query_id,
            revision,
            &selected,
            &BrowseClassificationFilter::default(),
        )?,
    )?;
    assert_eq!(locations(&store, board)?, ids);
    let evidence = {
        let mut statement = store.connection.prepare("SELECT s.relative_path_display FROM board_node_sources s JOIN board_nodes n ON n.id=s.node_id WHERE n.board_id=?1 ORDER BY n.z_order")?;
        statement
            .query_map([board], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    assert_eq!(evidence, ["image-000001.png", "image-000000.png"]);
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_partial_insert_failure_rolls_back_every_table_then_retries_same_envelope() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, ids) = source_rows(&store, folder.path(), 300)?;
    let board = document(&mut store)?;
    let operation = Uuid::new_v4();
    let command = library_command(root, &ids)?;
    store.connection.execute_batch("CREATE TEMP TRIGGER injected_append_failure BEFORE INSERT ON board_nodes WHEN new.z_order=2 BEGIN SELECT RAISE(ABORT,'injected third occurrence failure'); END;")?;
    let state = persistent_state(&store)?;
    assert!(
        store
            .apply_board_operation(board, 0, operation, &command, 1)
            .is_err()
    );
    assert_eq!(persistent_state(&store)?, state);
    store
        .connection
        .execute_batch("DROP TRIGGER injected_append_failure;")?;
    let receipt = store.apply_board_operation(board, 0, operation, &command, 1)?;
    assert!(!receipt.replayed);
    assert_eq!(receipt.committed_revision, 1);
    assert_eq!(locations(&store, board)?, ids);
    let state = persistent_state(&store)?;
    assert!(
        store
            .apply_board_operation(board, 0, operation, &command, 1)?
            .replayed
    );
    assert_eq!(persistent_state(&store)?, state);
    Ok(())
}

fn evidence_digest(store: &CatalogStore, node: Uuid) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let mut statement = store
        .connection
        .prepare("SELECT * FROM board_node_sources WHERE node_id=?1")?;
    let columns = statement.column_count();
    let values = statement.query_row([node], |row| {
        (0..columns)
            .map(|column| row.get::<_, rusqlite::types::Value>(column))
            .collect::<Result<Vec<_>, _>>()
    })?;
    // Tiny contract fixture only; never expose recovery paths in an assertion failure.
    Ok(Sha256::digest(format!("{values:?}").as_bytes()).into())
}

#[test]
fn source_append_evidence_preserves_existing_hidden_and_other_board_occurrences() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite"));
    let mut store = CatalogStore::open(&config)?;
    let (root, ids) = source_rows(&store, folder.path(), 3)?;
    let board = document(&mut store)?;
    let other = document(&mut store)?;
    apply(&mut store, board, &library_command(root, &ids[..2])?)?;
    apply(&mut store, board, &library_command(root, &ids[2..])?)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    apply(&mut store, other, &library_command(root, &ids)?)?;
    let original_ids = {
        let mut statement = store
            .connection
            .prepare("SELECT id FROM board_nodes ORDER BY id")?;
        statement
            .query_map([], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let original = original_ids
        .iter()
        .map(|id| Ok((*id, evidence_digest(&store, *id)?)))
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    store
        .connection
        .execute("UPDATE asset_locations SET byte_size=200", [])?;
    store.connection.execute("UPDATE assets SET width=777", [])?;
    apply(&mut store, board, &library_command(root, &ids[..2])?)?;
    assert_eq!(locations(&store, board)?, [ids[0], ids[1], ids[0], ids[1]]);
    for (id, digest) in &original {
        assert_eq!(evidence_digest(&store, *id)?, *digest);
    }
    let added = occurrences(&store, board)?
        .into_iter()
        .filter(|node| !original_ids.contains(&node.0))
        .map(|node| node.0)
        .collect::<Vec<_>>();
    assert_eq!(added.len(), 2);
    for (index, id) in added.iter().enumerate() {
        let values: (i64, i64) = store.connection.query_row(
            "SELECT byte_size,image_width FROM board_node_sources WHERE node_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(values, (200, 777));
        let digest = evidence_digest(&store, *id)?;
        let transaction = store.connection.unchecked_transaction()?;
        crate::schema::record_board_node_source(&transaction, *id, ids[index])?;
        transaction.commit()?;
        assert_eq!(
            evidence_digest(&store, *id)?,
            digest,
            "all recovery columns agree with the existing single-node writer"
        );
    }
    apply(&mut store, board, &BoardCommand::Undo)?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    drop(store);
    let store = CatalogStore::open(&config)?;
    for (id, digest) in original {
        assert_eq!(evidence_digest(&store, id)?, digest);
    }
    assert_eq!(locations(&store, board)?, [ids[0], ids[1], ids[0], ids[1]]);
    store.quick_check()?;
    Ok(())
}

#[test]
fn source_append_evidence_failure_rolls_back_all_tables_and_keeps_retry_identity() -> TestResult {
    for failure in ["RAISE(ABORT,'injected metadata failure')", "RAISE(IGNORE)"] {
        let folder = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let (root, ids) = source_rows(&store, folder.path(), 3)?;
        let board = document(&mut store)?;
        let command = library_command(root, &ids)?;
        let operation = Uuid::new_v4();
        store.connection.execute_batch(&format!("CREATE TEMP TRIGGER reject_last_source_evidence BEFORE INSERT ON board_node_sources WHEN new.relative_path_display='image-000002.png' BEGIN SELECT {failure}; END"))?;
        let state = persistent_state(&store)?;
        assert!(
            store
                .apply_board_operation(board, 0, operation, &command, 1)
                .is_err()
        );
        assert_eq!(persistent_state(&store)?, state);
        store
            .connection
            .execute_batch("DROP TRIGGER reject_last_source_evidence")?;
        assert!(
            !store
                .apply_board_operation(board, 0, operation, &command, 1)?
                .replayed
        );
        let state = persistent_state(&store)?;
        assert!(
            store
                .apply_board_operation(board, 0, operation, &command, 1)?
                .replayed
        );
        assert_eq!(persistent_state(&store)?, state);
        assert_eq!(locations(&store, board)?, ids);
        store.quick_check()?;
    }
    Ok(())
}

#[test]
fn source_append_receipt_precedes_source_resolution_and_expiry_never_creates_duplicates() -> TestResult {
    use super::super::OperationStep;
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, ids) = source_rows(&store, folder.path(), 3)?;
    let layout = query_layout(&mut store, &[root])?;
    let selected = layout.items.iter().map(|item| item.item_id).collect::<Vec<_>>();
    let board = document(&mut store)?;
    let operation = Uuid::new_v4();
    let command = query_command(
        layout.query_id,
        layout.revision,
        &selected,
        &BrowseClassificationFilter::default(),
    )?;
    let result = store.apply_board_operation_with_hook(board, 0, operation, &command, 1, &mut |step| {
        if matches!(step, OperationStep::Committed) {
            Err(CatalogError::InvalidBoardOperation)
        } else {
            Ok(())
        }
    });
    assert!(
        result.is_err(),
        "simulate a lost acknowledgement after a committed transaction"
    );
    assert_eq!(locations(&store, board)?.len(), ids.len());
    let nodes = occurrences(&store, board)?;
    store
        .connection
        .execute("DELETE FROM source_queries WHERE id=?1", [layout.query_id])?;
    store
        .connection
        .execute("DELETE FROM roots WHERE id=?1", [root])?;
    let state = persistent_state(&store)?;
    let receipt = store.apply_board_operation(board, 0, operation, &command, 2)?;
    assert!(receipt.replayed);
    assert_eq!(persistent_state(&store)?, state);
    let modified = query_command(
        layout.query_id,
        layout.revision,
        &selected[..1],
        &BrowseClassificationFilter::default(),
    )?;
    assert!(matches!(
        store.apply_board_operation(board, 0, operation, &modified, 2),
        Err(CatalogError::InvalidBoardOperation)
    ));
    for _ in 0..512 {
        apply(
            &mut store,
            board,
            &BoardCommand::SaveCamera {
                camera: crate::BoardCamera::new(0.0, 0.0, 0.0)?,
            },
        )?;
    }
    let state = persistent_state(&store)?;
    assert!(matches!(
        store.apply_board_operation(board, 0, operation, &command, 3),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(persistent_state(&store)?, state);
    let after = occurrences(&store, board)?;
    assert_eq!(
        after.iter().map(|node| node.0).collect::<Vec<_>>(),
        nodes.iter().map(|node| node.0).collect::<Vec<_>>()
    );
    assert!(after.iter().all(|node| node.1.is_none()));
    store.quick_check()?;
    Ok(())
}
