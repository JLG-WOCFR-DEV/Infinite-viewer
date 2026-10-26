use std::path::Path;

use atlas_library_scanner::ScanDepth;

use super::*;

#[test]
fn reversible_file_action_keeps_distinct_copies_and_stable_overlap_bindings() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let roots = [
        source(&store, &directory.path().join("first"))?,
        source(&store, &directory.path().join("first/sub"))?,
        source(&store, &directory.path().join("copy"))?,
    ];
    store.set_preferred_scan_depth(roots[0], ScanDepth::Recursive)?;
    let asset_id = image(&store, roots[0], "sub/image.png", true)?;
    for root_id in &roots[1..] {
        store.upsert_asset_location(&AssetLocationRecord {
            asset_id,
            root_id: *root_id,
            relative_path: "image.png".into(),
            file_id: None,
            byte_size: 100,
            modified_at: 1,
            last_seen_at: 1,
        })?;
    }
    choose(&mut store, &roots)?;
    let query = store.create_source_query(&roots, 1)?;
    let before = page(&mut store, query.query_id)?;
    assert_eq!(before.total, 2);
    let target = before
        .items
        .iter()
        .find(|item| item.asset.root_id == roots[0])
        .ok_or(CatalogError::AssetLocationNotFound)?;
    let target_id = target.item_id;
    let location = target.asset.location_key;
    store.set_canvas_position(
        roots[0],
        location,
        CanvasRect {
            x: 10.0,
            y: 20.0,
            width: 40.0,
            height: 20.0,
        },
        1,
    )?;
    store.set_file_location_missing(asset_id, location, true, 2)?;
    let after = page(&mut store, query.query_id)?;
    assert_eq!(
        after.total, 1,
        "trashing one physical file must not hide a distinct copy"
    );
    assert_eq!(after.items[0].asset.root_id, roots[2]);
    assert_eq!(after.items[0].asset.asset_id, asset_id);
    assert!(after.items[0].asset.favorite);
    assert_eq!(after.items[0].asset.rating, 5);
    {
        let transaction = store.connection.transaction()?;
        assert_eq!(
            crate::scan::reconcile_stale_locations_in_transaction(&transaction, roots[0], Uuid::new_v4(), 3)?,
            0
        );
        transaction.commit()?;
    }
    assert!(store.resolve_native_location(asset_id, location).is_ok());
    assert!(matches!(
        store.set_file_location_missing(Uuid::new_v4(), location, true, 3),
        Err(CatalogError::AssetLocationNotFound)
    ));
    store.set_file_location_missing(asset_id, location, false, 3)?;
    let restored = page(&mut store, query.query_id)?;
    assert_eq!(restored.total, 2);
    assert!(
        restored
            .items
            .iter()
            .any(|item| item.item_id == target_id && item.asset.location_key == location)
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE location_id = ?1",
            [location],
            |row| row.get::<_, i64>(0)
        )?,
        1
    );
    store.quick_check()?;
    Ok(())
}

fn schema_20_downgrade_sql() -> &'static str {
    "DROP TABLE trash_operations;
      DELETE FROM schema_migrations WHERE version = 21;
      DROP TRIGGER rename_query_entry_provenance_immutable;
      DROP TRIGGER rename_query_entry_delete_guard;
      DROP INDEX rename_entries_source_path_idx;
      DROP INDEX rename_entries_target_path_idx;
      DROP INDEX rename_entries_staging_path_idx;
      DROP TRIGGER rename_query_owner_delete_guard;
      DROP TRIGGER rename_entry_root_delete_guard;
      DROP TRIGGER rename_operation_root_immutable;
      DROP TRIGGER rename_operation_root_delete_guard;
      DROP TRIGGER rename_owner_kind_immutable;
      DROP TRIGGER rename_query_owner_valid;
      DROP TRIGGER rename_query_owner_immutable;
      DROP TRIGGER rename_entry_root_immutable;
      DROP TRIGGER rename_operation_root_anchor;
      DROP TRIGGER rename_entry_root_snapshot;
      DROP TABLE rename_entry_roots;
      DROP TABLE rename_query_owners;
      DROP TABLE rename_operation_roots;
      ALTER TABLE rename_operations DROP COLUMN owner_kind;
      DELETE FROM schema_migrations WHERE version = 20;"
}

#[cfg(unix)]
#[test]
fn schema_20_rename_ownership_rolls_back_and_preserves_legacy_journal()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = crate::schema::open_fixture_at(&config, 21)?;
    // A scanned real file supplies exact legacy location and filesystem evidence.
    image::ImageBuffer::from_pixel(7, 5, image::Rgba([11_u8, 23, 37, 255]))
        .save(directory.path().join("before.png"))?;
    crate::tests::reconcile_directory_snapshot(&mut store, directory.path(), 11)?;
    let operation =
        crate::tests::prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    store.prepare_rename_operation(&operation)?;
    let before = store.load_unresolved_rename_operations()?;
    store.connection.execute_batch(schema_20_downgrade_sql())?;
    assert_eq!(store.schema_version()?, 19);
    let faulty = format!(
        "{}\nSELECT missing_column FROM roots;",
        include_str!("../../migrations/0020_rename_source_ownership.sql")
    );
    assert!(crate::schema::apply_migration(&mut store.connection, 20, &faulty).is_err());
    assert_eq!(store.schema_version()?, 19);
    let tables: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'rename_entry_roots'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(tables, 0);
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let after = store.load_unresolved_rename_operations()?;
    assert!(before == after);
    assert!(
        store
            .connection
            .execute(
                "UPDATE rename_entry_roots SET root_id = ?1 WHERE operation_id = ?2",
                rusqlite::params![Uuid::new_v4(), operation.operation_id()]
            )
            .is_err()
    );
    assert!(
        store
            .connection
            .execute(
                "DELETE FROM rename_entry_roots WHERE operation_id = ?1",
                [operation.operation_id()]
            )
            .is_err()
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn schema_19_availability_rolls_back_and_reopens_without_changing_location_identity()
-> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let root = source(&store, &directory.path().join("source"))?;
    let asset_id = image(&store, root, "image.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let before = page(&mut store, query.query_id)?;
    let location = before.items[0].asset.location_key;
    store.connection.execute_batch(
        format!("{}\nDROP TRIGGER source_query_file_availability_revision;\nALTER TABLE asset_locations DROP COLUMN file_action_missing;\nDELETE FROM schema_migrations WHERE version = 19;", schema_20_downgrade_sql()).as_str(),
    )?;
    let faulty = format!(
        "{}\nSELECT missing_column FROM roots;",
        include_str!("../../migrations/0019_file_location_availability.sql")
    );
    assert!(crate::schema::apply_migration(&mut store.connection, 19, &faulty).is_err());
    assert_eq!(
        store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [asset_id],
            |row| row.get::<_, Uuid>(0)
        )?,
        location
    );
    drop(store);
    let mut reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
    let after = page(&mut reopened, query.query_id)?;
    assert_eq!(after.items, before.items);
    reopened.set_file_location_missing(asset_id, location, true, 4)?;
    drop(reopened);
    let mut reopened = CatalogStore::open(&config)?;
    assert_eq!(page(&mut reopened, query.query_id)?.total, 0);
    reopened.set_file_location_missing(asset_id, location, false, 5)?;
    assert_eq!(page(&mut reopened, query.query_id)?.items, before.items);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn removing_the_last_choice_keeps_explicit_empty_selection_after_reopening() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    assert!(!store.source_selection_initialized()?);
    let root = source(&store, &directory.path().join("source"))?;
    choose(&mut store, &[root])?;
    assert!(store.source_selection_initialized()?);
    assert!(store.remove_chosen_source(root, 2)?);
    drop(store);
    let reopened = CatalogStore::open(&config)?;
    assert!(reopened.source_selection_initialized()?);
    assert!(reopened.chosen_sources()?.is_empty());
    Ok(())
}

#[test]
fn schema_17_selection_is_backfilled_without_changing_choices() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let root = source(&store, &directory.path().join("source"))?;
    choose(&mut store, &[root])?;
    let choices = store.chosen_sources()?;
    store.connection.execute_batch(
        "DROP TRIGGER chosen_source_initializes_selection;
         DROP TABLE source_selection_state;
         DELETE FROM schema_migrations WHERE version = 18;",
    )?;
    let faulty = format!(
        "{}\nSELECT missing_column FROM roots;",
        include_str!("../../migrations/0018_source_selection_state.sql")
    );
    assert!(super::super::schema::apply_migration(&mut store.connection, 18, &faulty).is_err());
    assert!(store.source_selection_initialized().is_err());
    assert_eq!(store.chosen_sources()?, choices);
    drop(store);
    let reopened = CatalogStore::open(&config)?;
    assert!(reopened.source_selection_initialized()?);
    assert_eq!(reopened.chosen_sources()?, choices);
    Ok(())
}
use crate::{AssetLocationRecord, AssetRecord, CanvasRect, CatalogStoreConfig, RootRecord};

#[test]
fn source_selection_reconciles_missing_items_and_preserves_survivors_across_roots() -> Result<(), CatalogError>
{
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let roots = [
        source(&store, &temporary.path().join("first"))?,
        source(&store, &temporary.path().join("second"))?,
    ];
    for index in 0..3 {
        image(&store, roots[index % 2], &format!("image{index}.png"), true)?;
    }
    choose(&mut store, &roots)?;
    let query = store.create_source_query(&roots, 1)?;
    let filter = BrowseClassificationFilter::default();
    let layout = store.source_query_layout(query.query_id, query.revision, &filter, BrowseSort::default())?;
    let missing = Uuid::new_v4();
    let ids = [missing, layout.items[2].item_id, layout.items[0].item_id];
    let request = SourceQuerySelectionRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        filter: &filter,
        sort: BrowseSort::default(),
        selected_item_ids: &ids,
        active_item_id: Some(missing),
        selection_anchor_item_id: Some(missing),
        fallback_index: Some(100),
    };
    let result = store.reconcile_source_query_selection(request)?;
    assert_eq!(result.selected_item_ids, ids[1..]);
    assert_eq!(result.active_item_id, Some(ids[1]));
    assert_eq!(result.active_index, Some(2));
    assert_eq!(result.selection_anchor_item_id, result.active_item_id);
    let result = store.reconcile_source_query_selection(SourceQuerySelectionRequest {
        selected_item_ids: &[missing],
        ..request
    })?;
    assert_eq!(result.selected_item_ids, [layout.items[2].item_id]);
    assert_eq!(result.active_index, Some(2));
    let empty = store.reconcile_source_query_selection(SourceQuerySelectionRequest {
        selected_item_ids: &[],
        active_item_id: None,
        selection_anchor_item_id: None,
        ..request
    })?;
    assert!(empty.selected_item_ids.is_empty());
    assert!(empty.active_item_id.is_none());
    assert!(matches!(
        store.reconcile_source_query_selection(SourceQuerySelectionRequest {
            selected_item_ids: &[ids[1], ids[1]],
            ..request
        }),
        Err(CatalogError::InvalidSourceQuerySelection)
    ));
    assert!(matches!(
        store.reconcile_source_query_selection(SourceQuerySelectionRequest {
            expected_revision: query.revision + 1,
            ..request
        }),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    Ok(())
}

#[test]
fn source_selection_reconciles_more_than_one_resident_window_in_current_sort_order()
-> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    for index in 0..5_003 {
        image(&store, root, &format!("image{index}.png"), false)?;
    }
    choose(&mut store, &[root])?;
    let header = store.create_source_query(&[root], 1)?;
    let filter = BrowseClassificationFilter::default();
    let layout =
        store.source_query_layout(header.query_id, header.revision, &filter, BrowseSort::default())?;
    let ids = layout.items.iter().map(|item| item.item_id).collect::<Vec<_>>();
    let result = store.reconcile_source_query_selection(SourceQuerySelectionRequest {
        query_id: header.query_id,
        expected_revision: header.revision,
        filter: &filter,
        sort: BrowseSort {
            direction: BrowseSortDirection::Desc,
            ..BrowseSort::default()
        },
        selected_item_ids: &ids,
        active_item_id: Some(ids[0]),
        selection_anchor_item_id: Some(ids[1]),
        fallback_index: Some(0),
    })?;
    assert_eq!(result.selected_item_ids, ids);
    assert_eq!(result.active_index, Some(5_002));
    assert_eq!(result.selection_anchor_item_id, Some(ids[1]));
    Ok(())
}

#[test]
fn dense_source_search_stays_within_a_bounded_sql_instruction_envelope() -> Result<(), CatalogError> {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let root = source(&store, temporary.path())?;
    for index in 0..1_000 {
        search_image(&mut store, root, &format!("image{index}.png"), false)?;
    }
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let steps = Arc::new(AtomicUsize::new(0));
    let counted = steps.clone();
    // Deterministic VM work, not a host-dependent wall-time assertion. A nested FTS
    // scan of every document for every location exceeds this envelope at 1,000 rows.
    store.connection.progress_handler(
        1_000,
        Some(move || counted.fetch_add(1_000, Ordering::Relaxed) >= 2_000_000),
    )?;
    let result = store.search_source_query(SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "image",
        filter: &BrowseClassificationFilter::default(),
        sort: BrowseSort::default(),
        offset: 0,
        limit: 40,
    });
    store.connection.progress_handler(0, None::<fn() -> bool>)?;
    assert!(
        result.is_ok(),
        "dense search exceeded 2M SQL instructions: {} steps, {result:?}",
        steps.load(Ordering::Relaxed)
    );
    let page = result?;
    assert_eq!(page.total, 1_000);
    assert_eq!(page.items.len(), 40);
    Ok(())
}

#[test]
fn source_search_reports_disabled_fts_and_empty_terms() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    image(&store, root, "image.png", false)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let filter = BrowseClassificationFilter::default();
    assert!(matches!(
        store.search_source_query(SourceQuerySearchRequest {
            query_id: query.query_id,
            expected_revision: query.revision,
            query: "image",
            filter: &filter,
            sort: BrowseSort::default(),
            offset: 0,
            limit: 40,
        }),
        Err(CatalogError::Fts5Disabled)
    ));
    let mut store = CatalogStore::open_in_memory(true)?;
    let root = source(&store, temporary.path())?;
    search_image(&mut store, root, "image.png", false)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let result = store.search_source_query(SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "  ***  ",
        filter: &filter,
        sort: BrowseSort::default(),
        offset: 0,
        limit: 40,
    })?;
    assert_eq!(result.total, 0);
    assert_eq!(result.context_total, 1);
    assert!(result.items.is_empty());
    Ok(())
}

#[test]
fn source_search_preserves_global_ordinals_and_stable_ids_across_sources() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    search_image(&mut store, first, "image10.png", true)?;
    search_image(&mut store, first, "image1.png", false)?;
    let noted = search_image(&mut store, second, "image2.png", true)?;
    search_image(&mut store, second, "nested/image3.png", true)?;
    store.set_asset_note(noted, "Été lumière")?;
    choose(&mut store, &[first, second])?;
    let query = store.create_source_query(&[first, second], 1)?;
    let all = page(&mut store, query.query_id)?;
    let filter = BrowseClassificationFilter::default();
    let request = SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "  image2  ",
        filter: &filter,
        sort: BrowseSort::default(),
        offset: 0,
        limit: 40,
    };
    let result = store.search_source_query(request)?;
    assert_eq!(result.query, "image2");
    assert_eq!(
        (result.total, result.context_total, result.catalog_total),
        (1, 3, 4)
    );
    assert_eq!(result.items, vec![all.items[1].clone()]);
    let reverse = store.search_source_query(SourceQuerySearchRequest {
        sort: BrowseSort {
            direction: BrowseSortDirection::Desc,
            ..BrowseSort::default()
        },
        ..request
    })?;
    assert_eq!(reverse.items[0].item_id, result.items[0].item_id);
    assert_eq!(reverse.items[0].layout_index, 1);
    assert_eq!(
        store
            .search_source_query(SourceQuerySearchRequest {
                query: "ete lumi",
                ..request
            })?
            .total,
        1
    );
    assert_eq!(
        store
            .search_source_query(SourceQuerySearchRequest {
                query: "\" OR *",
                ..request
            })?
            .total,
        0
    );
    Ok(())
}

#[test]
fn search_metadata_updates_invalidate_query_revisions_and_keep_display_identity() -> Result<(), CatalogError>
{
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let root = source(&store, temporary.path())?;
    let asset_id = search_image(&mut store, root, "image.png", false)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let before = page(&mut store, query.query_id)?.items[0].item_id;
    let filter = BrowseClassificationFilter::default();
    let request = SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "lumiere",
        filter: &filter,
        sort: BrowseSort::default(),
        offset: 0,
        limit: 40,
    };
    store.set_asset_note(asset_id, "Lumière douce")?;
    assert!(matches!(
        store.search_source_query(request),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    let revision = store.source_query(query.query_id)?.revision;
    let result = store.search_source_query(SourceQuerySearchRequest {
        expected_revision: revision,
        ..request
    })?;
    assert_eq!(result.items[0].item_id, before);
    store.replace_search_document(&crate::SearchDocument {
        asset_id,
        file_name: "image.png".to_owned(),
        path: "image.png".to_owned(),
        tags: String::new(),
        metadata: "new token".to_owned(),
    })?;
    assert!(store.source_query(query.query_id)?.revision > revision);
    Ok(())
}

#[test]
fn source_search_deduplicates_overlapping_roots_but_keeps_separate_copies() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let parent = source(&store, &temporary.path().join("parent"))?;
    let child = source(&store, &temporary.path().join("parent/nested"))?;
    let copy = source(&store, &temporary.path().join("copy"))?;
    search_image(&mut store, parent, "nested/image.png", true)?;
    search_image(&mut store, child, "image.png", true)?;
    search_image(&mut store, copy, "image.png", true)?;
    store.set_preferred_scan_depth(parent, ScanDepth::Recursive)?;
    choose(&mut store, &[parent, child, copy])?;
    let query = store.create_source_query(&[parent, child, copy], 1)?;
    let filter = BrowseClassificationFilter::default();
    let result = store.search_source_query(SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "image",
        filter: &filter,
        sort: BrowseSort::default(),
        offset: 0,
        limit: 40,
    })?;
    assert_eq!(
        (result.total, result.context_total, result.catalog_total),
        (2, 2, 2)
    );
    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.asset.root_id)
            .collect::<HashSet<_>>(),
        HashSet::from([parent, copy])
    );
    assert_eq!(
        result
            .items
            .iter()
            .find(|item| item.asset.root_id == parent)
            .map(|item| item.layout_index),
        Some(0)
    );
    assert_eq!(
        result
            .items
            .iter()
            .find(|item| item.asset.root_id == copy)
            .map(|item| item.layout_index),
        Some(1)
    );
    Ok(())
}

#[test]
fn source_search_filters_before_pagination_and_rejects_stale_or_unbounded_requests()
-> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let root = source(&store, temporary.path())?;
    search_image(&mut store, root, "image1.png", false)?;
    search_image(&mut store, root, "image2.png", true)?;
    search_image(&mut store, root, "image3.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let filter = BrowseClassificationFilter {
        favorite_only: true,
        ..BrowseClassificationFilter::default()
    };
    let request = SourceQuerySearchRequest {
        query_id: query.query_id,
        expected_revision: query.revision,
        query: "image",
        filter: &filter,
        sort: BrowseSort::default(),
        offset: 1,
        limit: 1,
    };
    let result = store.search_source_query(request)?;
    assert_eq!(
        (result.total, result.context_total, result.items.len()),
        (2, 2, 1)
    );
    assert_eq!(result.items[0].layout_index, 1);
    for limit in [0, 101] {
        assert!(matches!(
            store.search_source_query(SourceQuerySearchRequest { limit, ..request }),
            Err(CatalogError::InvalidSourceQuerySearch)
        ));
    }
    let too_long = "x".repeat(513);
    assert!(matches!(
        store.search_source_query(SourceQuerySearchRequest {
            query: &too_long,
            ..request
        }),
        Err(CatalogError::InvalidSourceQuerySearch)
    ));
    store.set_preferred_scan_depth(root, ScanDepth::Recursive)?;
    assert!(matches!(
        store.search_source_query(request),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    Ok(())
}

#[test]
fn selected_query_items_resolve_off_page_in_caller_order_with_global_indices() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    image(&store, first, "image10.png", true)?;
    image(&store, first, "image1.png", false)?;
    image(&store, second, "image2.png", true)?;
    choose(&mut store, &[first, second])?;
    let query = store.create_source_query(&[first, second], 1)?;
    let before = page(&mut store, query.query_id)?.items;
    let ids = [before[2].item_id, before[0].item_id];
    let selected = store.source_query_items(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        &ids,
    )?;
    assert_eq!(selected, vec![before[2].clone(), before[0].clone()]);
    let sort = BrowseSort {
        direction: BrowseSortDirection::Desc,
        ..BrowseSort::default()
    };
    let selected = store.source_query_items(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        sort,
        &ids,
    )?;
    assert_eq!(
        selected.iter().map(|item| item.layout_index).collect::<Vec<_>>(),
        vec![0, 2]
    );
    let filter = BrowseClassificationFilter {
        favorite_only: true,
        ..BrowseClassificationFilter::default()
    };
    assert!(
        matches!(store.source_query_items(query.query_id, query.revision, &filter, sort, &ids), Err(CatalogError::SourceQueryItemNotFound { item_id, .. }) if item_id == before[0].item_id)
    );
    for invalid in [
        vec![],
        vec![ids[0], ids[0]],
        vec![ids[0]; MAX_QUERY_PAGE_SIZE + 1],
    ] {
        assert!(matches!(
            store.source_query_items(query.query_id, query.revision, &filter, sort, &invalid),
            Err(CatalogError::InvalidSourceQueryItems)
        ));
    }
    for invalid in [Uuid::new_v4(), before[0].asset.location_key] {
        assert!(matches!(
            store.source_query_items(
                query.query_id,
                query.revision,
                &BrowseClassificationFilter::default(),
                sort,
                &[invalid]
            ),
            Err(CatalogError::SourceQueryItemNotFound { .. })
        ));
    }
    let other = store.create_source_query(&[first, second], 2)?;
    assert!(matches!(
        store.source_query_items(
            other.query_id,
            other.revision,
            &BrowseClassificationFilter::default(),
            sort,
            &ids
        ),
        Err(CatalogError::SourceQueryItemNotFound { .. })
    ));
    assert_eq!(
        store
            .source_query_items(
                query.query_id,
                query.revision,
                &BrowseClassificationFilter::default(),
                BrowseSort::default(),
                &ids
            )?
            .len(),
        2
    );
    Ok(())
}

#[test]
fn selected_query_items_rebind_changed_representatives_before_the_next_page() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let parent = source(&store, &temporary.path().join("parent"))?;
    let child = source(&store, &temporary.path().join("parent/nested"))?;
    image(&store, parent, "nested/image.png", true)?;
    image(&store, child, "image.png", true)?;
    store.set_preferred_scan_depth(parent, ScanDepth::Recursive)?;
    choose(&mut store, &[parent, child])?;
    let query = store.create_source_query(&[parent, child], 1)?;
    let original = page(&mut store, query.query_id)?.items.remove(0);
    store.remove_chosen_source(parent, 2)?;
    let revision = store.source_query(query.query_id)?.revision;
    assert!(matches!(
        store.source_query_items(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            &[original.item_id]
        ),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    let rebound = store
        .source_query_items(
            query.query_id,
            revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            &[original.item_id],
        )?
        .remove(0);
    assert_eq!(rebound.asset.root_id, child);
    assert_ne!(rebound.asset.location_key, original.asset.location_key);
    rename_location(&store, rebound.asset.location_key, "renamed.png")?;
    let revision = store.source_query(query.query_id)?.revision;
    let renamed = store
        .source_query_items(
            query.query_id,
            revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            &[original.item_id],
        )?
        .remove(0);
    assert_eq!(renamed.item_id, original.item_id);
    assert_eq!(renamed.asset.relative_path, "renamed.png");
    store.quick_check()?;
    Ok(())
}

#[test]
fn native_layout_matches_global_pages_and_keeps_display_identity_when_the_representative_changes()
-> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let parent = source(&store, &directory.path().join("parent"))?;
    let child = source(&store, &directory.path().join("parent/nested"))?;
    let copy = source(&store, &directory.path().join("copy"))?;
    image(&store, parent, "image2.png", true)?;
    image(&store, parent, "nested/image10.png", false)?;
    image(&store, child, "image10.png", true)?;
    image(&store, copy, "image1.png", true)?;
    store.set_preferred_scan_depth(parent, ScanDepth::Recursive)?;
    choose(&mut store, &[parent, child, copy])?;
    let query = store.create_source_query(&[parent, child, copy], 1)?;
    let layout = store.source_query_layout(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
    )?;
    let paged = page(&mut store, query.query_id)?;
    assert_eq!(layout.catalog_total, 3);
    assert_eq!(
        layout
            .items
            .iter()
            .map(|item| (
                item.item_id,
                item.root_id,
                item.asset.location_key,
                item.asset.asset_id
            ))
            .collect::<Vec<_>>(),
        paged
            .items
            .iter()
            .map(|item| (
                item.item_id,
                item.asset.root_id,
                item.asset.location_key,
                item.asset.asset_id
            ))
            .collect::<Vec<_>>()
    );
    assert!(layout.items.iter().all(|item| item.asset.canvas_rect.is_none()));
    let shared = layout.items[2].clone();
    assert_eq!(shared.root_id, parent);
    store.remove_chosen_source(parent, 2)?;
    let revision = store.source_query(query.query_id)?.revision;
    assert!(
        store
            .source_query_layout(
                query.query_id,
                query.revision,
                &BrowseClassificationFilter::default(),
                BrowseSort::default()
            )
            .is_err()
    );
    let reduced = store.source_query_layout(
        query.query_id,
        revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
    )?;
    assert_eq!(reduced.items.len(), 2);
    assert_eq!(reduced.items[1].item_id, shared.item_id);
    assert_eq!(reduced.items[1].root_id, child);
    assert_ne!(reduced.items[1].asset.location_key, shared.asset.location_key);
    let filtered = store.source_query_layout(
        query.query_id,
        revision,
        &BrowseClassificationFilter {
            favorite_only: true,
            minimum_rating: Some(5),
            label: None,
        },
        BrowseSort::default(),
    )?;
    assert_eq!(filtered.items.len(), 2);
    Ok(())
}

#[test]
fn native_layout_covers_items_beyond_the_resident_page_limit() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, directory.path())?;
    for index in 0..5_001 {
        image(&store, root, &format!("image{index}.png"), false)?;
    }
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let layout = store.source_query_layout(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
    )?;
    assert_eq!(layout.items.len(), 5_001);
    let last = store.source_query_page(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        5_000,
        1,
    )?;
    assert_eq!(last.items[0].item_id, layout.items[5_000].item_id);
    assert_eq!(
        last.items[0].asset.location_key,
        layout.items[5_000].asset.location_key
    );
    Ok(())
}

#[test]
#[ignore = "optimized native query-layout evidence; output and machine environment required"]
fn optimized_source_query_layout_report() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let output = std::path::PathBuf::from(std::env::var("INFINITE_VIEWER_QUERY_LAYOUT_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity required".into());
    }
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    if !output.starts_with(workspace.join("artifacts")) {
        return Err("output must belong to artifacts".into());
    }
    let mut scenarios = Vec::new();
    for count in [1_000, 10_000] {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let roots = (0..24)
            .map(|index| source(&store, &directory.path().join(format!("source-{index}"))))
            .collect::<Result<Vec<_>, _>>()?;
        for index in 0..count {
            image(&store, roots[index % 24], &format!("image{index}.png"), false)?;
        }
        choose(&mut store, &roots)?;
        let query = store.create_source_query(&roots, 1)?;
        let filter = BrowseClassificationFilter::default();
        let sort = BrowseSort::default();
        let cold = Instant::now();
        let first = store.source_query_layout(query.query_id, query.revision, &filter, sort)?;
        let cold_ms = cold.elapsed().as_secs_f64() * 1_000.0;
        assert_eq!(first.items.len(), count);
        let started = Instant::now();
        let mut samples = Vec::new();
        for _ in 0..200 {
            let measured = Instant::now();
            let result = store.source_query_layout(query.query_id, query.revision, &filter, sort)?;
            std::hint::black_box(result);
            samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
            if samples.len() >= 20 && started.elapsed() >= Duration::from_secs(2) {
                break;
            }
        }
        let duration = started.elapsed().as_secs_f64() * 1_000.0;
        samples.sort_by(f64::total_cmp);
        let p = |percent: usize| samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"name":format!("complete-layout-{count}-24-sources"),"itemCount":count,"sourceCount":24,"coldBindingMs":cold_ms,"sampleCount":samples.len(),"durationMs":duration,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last().copied().ok_or("empty samples")?,"scope":"complete global SQL scope/filter/order, minimal metadata, stable display-ID binding and atomic commit; synthetic catalogue, no files, IPC, GPU or frame"}));
        let started = Instant::now();
        let mut samples = Vec::new();
        for _ in 0..200_000 {
            let measured = Instant::now();
            store.with_source_query_revision(query.query_id, query.revision, || {
                std::hint::black_box(first.items.len())
            })?;
            samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
            if samples.len() >= 20 && started.elapsed() >= Duration::from_secs(2) {
                break;
            }
        }
        let duration = started.elapsed().as_secs_f64() * 1_000.0;
        samples.sort_by(f64::total_cmp);
        let p = |percent: usize| samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"name":format!("verified-consumer-{count}-24-sources"),"itemCount":count,"sourceCount":24,"sampleCount":samples.len(),"durationMs":duration,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last().copied().ok_or("empty samples")?,"scope":"uncontended immediate transaction, revision and membership verification, trivial consumer and commit; in-memory synthetic catalogue, excluding disk durability, native host lock, scene installation, IPC, GPU and frame"}));
        for selection_count in [1, 128, count.min(MAX_QUERY_PAGE_SIZE)] {
            let ids = first
                .items
                .iter()
                .rev()
                .take(selection_count)
                .map(|item| item.item_id)
                .collect::<Vec<_>>();
            let started = Instant::now();
            let mut samples = Vec::new();
            for _ in 0..200 {
                let measured = Instant::now();
                let result = store.source_query_items(query.query_id, query.revision, &filter, sort, &ids)?;
                assert_eq!(result.len(), selection_count);
                std::hint::black_box(result);
                samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
                if samples.len() >= 20 && started.elapsed() >= Duration::from_secs(2) {
                    break;
                }
            }
            let duration = started.elapsed().as_secs_f64() * 1_000.0;
            samples.sort_by(f64::total_cmp);
            let p = |percent: usize| samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("selected-items-{selection_count}-from-{count}-24-sources"),"itemCount":count,"selectionCount":selection_count,"sourceCount":24,"sampleCount":samples.len(),"durationMs":duration,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last().copied().ok_or("empty samples")?,"scope":"global SQL scope/filter/order, off-page metadata in caller order, revision fence and refreshed real-location bindings; warmed in-memory synthetic catalogue, no files, IPC, decode, GPU or frame"}));
        }
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let mut fingerprint = Sha256::new();
    for relative in [
        "crates/catalog-store/src/lib.rs",
        "crates/catalog-store/src/assets.rs",
        "crates/catalog-store/src/canvas.rs",
        "crates/catalog-store/src/browse.rs",
        "crates/catalog-store/src/cache.rs",
        "crates/catalog-store/src/collections.rs",
        "crates/catalog-store/src/file_type.rs",
        "crates/catalog-store/src/geometry.rs",
        "crates/catalog-store/src/rename.rs",
        "crates/catalog-store/src/scan.rs",
        "crates/catalog-store/src/schema.rs",
        "crates/catalog-store/src/search.rs",
        "crates/catalog-store/src/storage.rs",
        "crates/catalog-store/src/source_query.rs",
        "crates/catalog-store/src/source_query/tests.rs",
        "apps/desktop/src-tauri/src/viewport_catalog.rs",
        "apps/desktop/src-tauri/src/viewport_host/grid.rs",
        "apps/desktop/src-tauri/src/viewport_host/canvas.rs",
        "apps/desktop/src-tauri/src/lib.rs",
        "apps/desktop/src-tauri/src/source_query_commands.rs",
        "crates/atlas-app/src/lib.rs",
        "Cargo.lock",
    ] {
        fingerprint.update(relative.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(relative))?);
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-source-query-layout","phase":"after","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"machine":machine,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"qualification":"new native aggregate layout protocol; no historical comparable report; no frame/throughput/release qualification and no existing budget changed"});
    std::fs::create_dir_all(output.parent().ok_or("output parent missing")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

fn folder_candidate(path: &Path) -> Result<SourceFolderCandidate, CatalogError> {
    let file_id_key = match atlas_native_file_id::probe_path(path).map_err(std::io::Error::other)? {
        atlas_native_file_id::NativeFileIdProbe::Supported(key) => Some(key),
        atlas_native_file_id::NativeFileIdProbe::Unsupported(_) => None,
    };
    Ok(SourceFolderCandidate {
        provisional_root_id: Uuid::new_v4(),
        path_key: NativePathKey::from_absolute_path(path)?,
        file_id_key,
        name: "Folder".to_owned(),
    })
}

#[test]
fn folder_batches_reuse_ordered_root_identity_and_preferences_without_scanning() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first)?;
    std::fs::create_dir(&second)?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let existing = source(&store, &first)?;
    let asset = image(&store, existing, "kept.png", true)?;
    store.set_asset_note(asset, "Keep classification and note")?;
    store.set_preferred_scan_depth(existing, ScanDepth::Recursive)?;
    let folders = [folder_candidate(&second)?, folder_candidate(&first)?];
    let batch = store.choose_source_folders(&folders, 2)?;
    assert_eq!(batch.source_ids[1], existing);
    assert_eq!(
        batch
            .chosen_sources
            .iter()
            .map(|source| source.root_id)
            .collect::<Vec<_>>(),
        batch.source_ids
    );
    assert_eq!(store.preferred_scan_depth(existing)?, ScanDepth::Recursive);
    assert!(store.recent_library_roots(24)?.is_empty());
    let again = store.choose_source_folders(&folders, 3)?;
    assert_eq!(again, batch);
    drop(store);
    let reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.chosen_sources()?, batch.chosen_sources);
    assert_eq!(
        reopened.asset_note(asset)?,
        Some("Keep classification and note".to_owned())
    );
    assert!(reopened.list_browse_assets(existing, 0, 10)?.assets[0].favorite);
    Ok(())
}

#[test]
fn folder_batch_limits_duplicates_and_write_failure_leave_no_partial_roots() -> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = folder_candidate(directory.path())?;
    assert!(store.choose_source_folders(&[], 1).is_err());
    assert!(store.choose_source_folders(&vec![first.clone(); 25], 1).is_err());
    assert!(
        store
            .choose_source_folders(&[first.clone(), first.clone()], 1)
            .is_err()
    );
    let other = directory.path().join("other");
    std::fs::create_dir(&other)?;
    let second = folder_candidate(&other)?;
    store.connection.execute_batch("CREATE TRIGGER fail_second_choice BEFORE INSERT ON chosen_sources WHEN NEW.position = 1 BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;")?;
    assert!(
        store
            .choose_source_folders(&[first.clone(), second.clone()], 1)
            .is_err()
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM roots", [], |row| row.get::<_, i64>(0))?,
        0
    );
    assert!(store.chosen_sources()?.is_empty());
    store
        .connection
        .execute_batch("DROP TRIGGER fail_second_choice")?;
    let roots = (0..24)
        .map(|index| source(&store, &directory.path().join(format!("existing-{index}"))))
        .collect::<Result<Vec<_>, _>>()?;
    choose(&mut store, &roots)?;
    assert!(matches!(
        store.choose_source_folders(&[first, second], 2),
        Err(CatalogError::ChosenSourceLimitExceeded)
    ));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM roots", [], |row| row.get::<_, i64>(0))?,
        24
    );
    assert_eq!(store.chosen_sources()?.len(), 24);
    Ok(())
}

#[test]
fn folder_batch_moves_preserve_identity_and_duplicate_directory_identity_rolls_back()
-> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let original = directory.path().join("original");
    let moved = directory.path().join("moved");
    std::fs::create_dir(&original)?;
    let first = folder_candidate(&original)?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = store
        .choose_source_folders(std::slice::from_ref(&first), 1)?
        .source_ids[0];
    let asset = image(&store, root, "keep.png", true)?;
    std::fs::rename(&original, &moved)?;
    let second = folder_candidate(&moved)?;
    if first.file_id_key.is_none() {
        return Ok(());
    }
    assert!(store.choose_source_folders(&[first, second.clone()], 2).is_err());
    assert_eq!(store.source_scan_path(root)?, original);
    let admitted = store.choose_source_folders(std::slice::from_ref(&second), 3)?;
    assert_eq!(admitted.source_ids, [root]);
    assert_eq!(store.source_scan_path(root)?, moved);
    assert_eq!(store.list_browse_assets(root, 0, 10)?.assets[0].asset_id, asset);
    Ok(())
}

#[test]
fn bound_scan_rejects_replacement_and_rolls_back_root_and_scan_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("folder");
    std::fs::create_dir(&path)?;
    let first = folder_candidate(&path)?;
    if first.file_id_key.is_none() {
        return Ok(());
    }
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = store
        .choose_source_folders(std::slice::from_ref(&first), 1)?
        .source_ids[0];
    store.set_preferred_scan_depth(root, ScanDepth::Recursive)?;
    let asset = image(&store, root, "keep.png", true)?;
    std::fs::rename(&path, directory.path().join("old"))?;
    std::fs::create_dir(&path)?;
    let session =
        atlas_library_scanner::ScanSession::start(&path, atlas_library_scanner::ScanOptions::default())?;
    assert!(
        matches!(store.begin_source_scan_with_depth(&session.progress(), 30_000, ScanDepth::Direct, root), Err(CatalogError::SourceScanIdentityChanged(id)) if id == root)
    );
    assert_eq!(store.source_scan_path(root)?, path);
    assert_eq!(store.preferred_scan_depth(root)?, ScanDepth::Recursive);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM roots", [], |row| row.get::<_, i64>(0))?,
        1
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM root_scan_state", [], |row| row
                .get::<_, i64>(0))?,
        0
    );
    assert_eq!(store.list_browse_assets(root, 0, 10)?.assets[0].asset_id, asset);
    let replacement = store.choose_source_folders(&[folder_candidate(&path)?], 2)?;
    assert_ne!(replacement.source_ids, [root]);
    assert_eq!(store.chosen_sources()?.len(), 2);
    assert!(matches!(
        store.source_scan_path(root),
        Err(CatalogError::RootNotFound(_))
    ));
    assert_eq!(store.preferred_scan_depth(root)?, ScanDepth::Recursive);
    Ok(())
}

fn search_image(
    store: &mut CatalogStore,
    root_id: Uuid,
    path: &str,
    favorite: bool,
) -> Result<Uuid, CatalogError> {
    let asset_id = image(store, root_id, path, favorite)?;
    store.replace_search_document(&crate::SearchDocument {
        asset_id,
        file_name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        path: path.to_owned(),
        tags: String::new(),
        metadata: String::new(),
    })?;
    Ok(asset_id)
}

fn source(store: &CatalogStore, path: &Path) -> Result<Uuid, CatalogError> {
    let id = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id,
        path: path.to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    Ok(id)
}

fn image(store: &CatalogStore, root_id: Uuid, path: &str, favorite: bool) -> Result<Uuid, CatalogError> {
    let id = Uuid::new_v4();
    store.upsert_asset(&AssetRecord {
        id,
        content_hash: None,
        media_type: "image/png".to_owned(),
        width: Some(400),
        height: Some(200),
        captured_at: Some(10),
        rating: if favorite { 5 } else { 1 },
        favorite,
        label: None,
        missing: false,
        geometry_revision: 0,
        created_at: 1,
        updated_at: 1,
    })?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: id,
        root_id,
        relative_path: path.into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    Ok(id)
}

fn choose(store: &mut CatalogStore, ids: &[Uuid]) -> Result<(), CatalogError> {
    store.choose_sources(
        &ids.iter()
            .enumerate()
            .map(|(index, id)| (*id, format!("Source {index}")))
            .collect::<Vec<_>>(),
        1,
    )?;
    Ok(())
}

fn page(store: &mut CatalogStore, id: Uuid) -> Result<SourceQueryPage, CatalogError> {
    let revision = store.source_query(id)?.revision;
    store.source_query_page(
        id,
        revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        0,
        20,
    )
}

#[test]
fn chosen_sources_are_explicit_ordered_atomic_and_survive_disconnect_and_reopen() -> Result<(), CatalogError>
{
    let temporary = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(temporary.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    assert!(store.chosen_sources()?.is_empty());
    assert!(matches!(
        store.choose_sources(
            &[
                (first, "First".to_owned()),
                (Uuid::new_v4(), "Unknown".to_owned())
            ],
            1
        ),
        Err(CatalogError::RootNotFound(_))
    ));
    assert!(store.chosen_sources()?.is_empty());
    store.choose_sources(
        &[(second, "Deuxième".to_owned()), (first, "Premier".to_owned())],
        10,
    )?;
    let chosen = store.chosen_sources()?;
    assert_eq!(
        chosen.iter().map(|entry| entry.root_id).collect::<Vec<_>>(),
        [second, first]
    );
    drop(store);
    let mut reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.chosen_sources()?, chosen);
    // Nonexistent/disconnected directories remain explicit sources, not silently discarded.
    assert!(!reopened.source_scan_path(first)?.exists());
    reopened.choose_sources(&[(first, "Not a rename".to_owned())], 20)?;
    assert_eq!(reopened.chosen_sources()?, chosen);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn registry_rejects_duplicates_invalid_names_and_global_limit_without_partial_changes()
-> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let roots = (0..25)
        .map(|index| source(&store, &temporary.path().join(format!("source-{index}"))))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(matches!(
        store.choose_sources(&[(roots[0], "A".to_owned()), (roots[0], "A".to_owned())], 1),
        Err(CatalogError::InvalidSourceQueryMembership)
    ));
    for invalid in ["  ".to_owned(), "\nname".to_owned(), "a".repeat(81)] {
        assert!(matches!(
            store.choose_sources(&[(roots[0], invalid)], 1),
            Err(CatalogError::InvalidChosenSourceName)
        ));
    }
    assert!(store.chosen_sources()?.is_empty());
    choose(&mut store, &roots[..24])?;
    let before = store.chosen_sources()?;
    assert!(matches!(
        store.choose_sources(&[(roots[24], "Overflow".to_owned())], 1),
        Err(CatalogError::ChosenSourceLimitExceeded)
    ));
    assert_eq!(store.chosen_sources()?, before);
    let query = store.create_source_query(&[roots[0], roots[3]], 1)?;
    assert!(store.remove_chosen_source(roots[3], 2)?);
    let removed_revision = store.source_query(query.query_id)?.revision;
    assert!(!store.remove_chosen_source(roots[3], 3)?);
    assert_eq!(store.source_query(query.query_id)?.revision, removed_revision);
    choose(&mut store, &roots[24..])?;
    assert_eq!(
        store.chosen_sources()?.last().map(|entry| entry.root_id),
        Some(roots[24])
    );
    Ok(())
}

#[test]
fn query_membership_is_revision_checked_and_reopening_preserves_item_identities() -> Result<(), CatalogError>
{
    let temporary = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(temporary.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    image(&store, first, "a.png", true)?;
    image(&store, second, "b.png", true)?;
    choose(&mut store, &[first, second])?;
    let query = store.create_source_query(&[second, first], 1)?;
    let before = page(&mut store, query.query_id)?;
    let changed = store.set_source_query_members(query.query_id, query.revision, &[first, second], 2)?;
    assert_eq!(changed.revision, query.revision + 1);
    assert!(matches!(
        store.set_source_query_members(query.query_id, query.revision, &[second], 3),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    assert!(matches!(
        store.set_source_query_members(query.query_id, changed.revision, &[first, Uuid::new_v4()], 3),
        Err(CatalogError::SourceNotChosen(_))
    ));
    assert_eq!(store.source_query(query.query_id)?, changed);
    assert_eq!(
        store.set_source_query_members(query.query_id, changed.revision, &[first, second], 4)?,
        changed
    );
    drop(store);
    let mut reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.source_query(query.query_id)?, changed);
    let after = page(&mut reopened, query.query_id)?;
    assert_eq!(
        before.items.iter().map(|item| item.item_id).collect::<Vec<_>>(),
        after.items.iter().map(|item| item.item_id).collect::<Vec<_>>()
    );
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn global_natural_order_and_filters_apply_before_pagination() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    for name in ["image10.png", "image2.png"] {
        image(&store, first, name, true)?;
    }
    for name in ["image1.png", "image02.png"] {
        image(&store, second, name, true)?;
    }
    image(&store, first, "ignore.png", false)?;
    choose(&mut store, &[first, second])?;
    let query = store.create_source_query(&[first, second], 1)?;
    let filter = BrowseClassificationFilter {
        favorite_only: true,
        ..Default::default()
    };
    let result = store.source_query_page(
        query.query_id,
        query.revision,
        &filter,
        BrowseSort::default(),
        1,
        2,
    )?;
    assert_eq!(result.catalog_total, 5);
    assert_eq!(result.total, 4);
    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.asset.file_name.as_str())
            .collect::<Vec<_>>(),
        ["image2.png", "image02.png"]
    );
    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.layout_index)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.asset.root_id)
            .collect::<Vec<_>>(),
        [first, second]
    );
    assert!(
        result
            .items
            .iter()
            .all(|item| item.asset.root_id != result.query_id)
    );
    let reverse = store.source_query_page(
        query.query_id,
        query.revision,
        &filter,
        BrowseSort {
            field: BrowseSortField::Name,
            direction: BrowseSortDirection::Desc,
        },
        0,
        1,
    )?;
    assert_eq!(reverse.items[0].asset.file_name, "image10.png");
    Ok(())
}

#[test]
fn overlapping_sources_deduplicate_paths_keep_distinct_copies_and_rebind_stably() -> Result<(), CatalogError>
{
    let temporary = tempfile::tempdir()?;
    let parent_path = temporary.path().join("parent");
    let mut store = CatalogStore::open_in_memory(false)?;
    let parent = source(&store, &parent_path)?;
    let child = source(&store, &parent_path.join("nested"))?;
    let copy = source(&store, &temporary.path().join("copy"))?;
    image(&store, parent, "top.png", true)?;
    let parent_asset = image(&store, parent, "nested/shared.png", true)?;
    image(&store, child, "shared.png", true)?;
    image(&store, copy, "shared.png", true)?;
    store.set_asset_note(parent_asset, "Keep this original note")?;
    choose(&mut store, &[parent, child, copy])?;
    let query = store.create_source_query(&[parent, child, copy], 1)?;
    let direct_query = store.create_source_query(&[parent], 1)?;
    let direct = page(&mut store, direct_query.query_id)?;
    assert_eq!((direct.total, direct.catalog_total), (1, 2));
    let before = page(&mut store, query.query_id)?;
    assert_eq!((before.total, before.catalog_total), (3, 3));
    let shared = before
        .items
        .iter()
        .find(|item| item.asset.root_id == child)
        .ok_or(CatalogError::MalformedSourceQuery)?
        .item_id;
    store.set_preferred_scan_depth(parent, ScanDepth::Recursive)?;
    assert!(matches!(
        store.source_query_page(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            0,
            20
        ),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    let recursive = page(&mut store, query.query_id)?;
    let rebound = recursive
        .items
        .iter()
        .find(|item| item.asset.asset_id == parent_asset)
        .ok_or(CatalogError::MalformedSourceQuery)?;
    assert_eq!(rebound.item_id, shared);
    assert_eq!(recursive.total, 3);
    assert!(store.remove_chosen_source(parent, 3)?);
    let remaining = page(&mut store, query.query_id)?;
    assert_eq!((remaining.total, remaining.catalog_total), (2, 2));
    assert_eq!(
        remaining
            .items
            .iter()
            .find(|item| item.asset.root_id == child)
            .map(|item| item.item_id),
        Some(shared)
    );
    assert_eq!(
        store.asset_note(parent_asset)?.as_deref(),
        Some("Keep this original note")
    );
    assert_eq!(store.list_browse_assets(parent, 0, 20)?.total, 2);
    assert_eq!(page(&mut store, direct_query.query_id)?.total, 0);
    store.quick_check()?;
    Ok(())
}

#[test]
fn query_revisions_follow_scan_classification_and_scope_without_polluting_other_queries()
-> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = source(&store, &temporary.path().join("first"))?;
    let second = source(&store, &temporary.path().join("second"))?;
    let asset = image(&store, first, "a.png", false)?;
    choose(&mut store, &[first, second])?;
    let query = store.create_source_query(&[first], 1)?;
    let independent = store.create_source_query(&[second], 1)?;
    store.update_asset_classification(asset, 5, true, None, 2)?;
    assert!(store.source_query(query.query_id)?.revision > query.revision);
    assert_eq!(store.source_query(independent.query_id)?, independent);
    let before = store.source_query(query.query_id)?.revision;
    store.connection.execute(
        "INSERT INTO root_scan_state(root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count, last_completed_scan_id)
         VALUES (?1, 1, 2, 1, 0, ?2)", params![first, Uuid::new_v4()],
    )?;
    assert_eq!(store.source_query(query.query_id)?.revision, before + 1);
    let before = store.source_query(query.query_id)?.revision;
    store.set_preferred_scan_depth(first, ScanDepth::Recursive)?;
    assert_eq!(store.source_query(query.query_id)?.revision, before + 1);
    store.set_preferred_scan_depth(first, ScanDepth::Recursive)?;
    assert_eq!(store.source_query(query.query_id)?.revision, before + 1);
    let before = store.source_query(query.query_id)?.revision;
    store.set_asset_geometry(asset, None, 2.0, 3)?;
    assert!(store.source_query(query.query_id)?.revision > before);
    assert_eq!(store.source_query(independent.query_id)?, independent);
    Ok(())
}

#[test]
fn verified_query_consumer_fences_content_writes_and_never_runs_for_a_stale_revision()
-> Result<(), CatalogError> {
    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut reader = CatalogStore::open(&config)?;
    let root = source(&reader, directory.path())?;
    let asset = image(&reader, root, "a.png", false)?;
    choose(&mut reader, &[root])?;
    let query = reader.create_source_query(&[root], 1)?;
    let writer = CatalogStore::open(&config)?;
    writer.connection.busy_timeout(std::time::Duration::ZERO)?;
    let value = reader.with_source_query_revision(query.query_id, query.revision, || {
        let mutation = writer.update_asset_classification(asset, 5, true, None, 2);
        assert!(matches!(mutation, Err(CatalogError::Sqlite(error))
            if error.sqlite_error_code()==Some(rusqlite::ErrorCode::DatabaseBusy)));
        "accepted"
    })?;
    assert_eq!(value, "accepted");
    assert!(writer.update_asset_classification(asset, 5, true, None, 2)?);
    let mut called = false;
    let rejected = reader.with_source_query_revision(query.query_id, query.revision, || called = true);
    assert!(matches!(
        rejected,
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    assert!(!called);
    let current = reader.source_query(query.query_id)?;
    reader.with_source_query_revision(query.query_id, current.revision, || ())?;
    Ok(())
}

#[test]
fn query_item_identity_follows_a_renamed_catalogue_location() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    image(&store, root, "before.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let before = page(&mut store, query.query_id)?.items.remove(0);
    let relative = NativePathKey::from_relative_path(Path::new("after.png"))?;
    store.connection.execute(
        "UPDATE asset_locations SET relative_path = 'after.png', relative_path_display = 'after.png', relative_path_key = ?2 WHERE location_id = ?1",
        params![before.asset.location_key, relative.as_blob()],
    )?;
    let after = page(&mut store, query.query_id)?.items.remove(0);
    assert_eq!(after.item_id, before.item_id);
    assert_eq!(after.asset.location_key, before.asset.location_key);
    assert_eq!(after.asset.file_name, "after.png");
    Ok(())
}

#[test]
fn relinking_a_source_invalidates_its_snapshot_and_preserves_item_identity() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, &temporary.path().join("before"))?;
    image(&store, root, "same.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let before = page(&mut store, query.query_id)?.items.remove(0);
    store.upsert_root(&RootRecord {
        id: root,
        path: temporary.path().join("after"),
        volume_id: None,
        created_at: 1,
    })?;
    assert!(matches!(
        store.source_query_page(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            0,
            20
        ),
        Err(CatalogError::SourceQueryRevisionConflict { .. })
    ));
    let after = page(&mut store, query.query_id)?.items.remove(0);
    assert_eq!(before.item_id, after.item_id);
    assert_eq!(before.asset.location_key, after.asset.location_key);
    assert!(Path::new(&after.asset.absolute_path).starts_with(temporary.path().join("after")));
    Ok(())
}

#[test]
fn limits_unknown_members_and_malformed_native_keys_fail_without_creating_partial_items()
-> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    let asset = image(&store, root, "image.png", true)?;
    assert!(matches!(
        store.create_source_query(&[root], 1),
        Err(CatalogError::SourceNotChosen(_))
    ));
    choose(&mut store, &[root])?;
    assert!(matches!(
        store.create_source_query(&[], 1),
        Err(CatalogError::InvalidSourceQueryMembership)
    ));
    assert!(matches!(
        store.create_source_query(&[root, root], 1),
        Err(CatalogError::InvalidSourceQueryMembership)
    ));
    let query = store.create_source_query(&[root], 1)?;
    for limit in [0, 5_001] {
        assert!(matches!(
            store.source_query_page(
                query.query_id,
                query.revision,
                &BrowseClassificationFilter::default(),
                BrowseSort::default(),
                0,
                limit
            ),
            Err(CatalogError::InvalidSourceQueryPage)
        ));
    }
    let invalid = NativePathKey::from_absolute_path(&temporary.path().join("not-relative"))?;
    store.connection.execute(
        "UPDATE asset_locations SET relative_path_key = ?2 WHERE asset_id = ?1",
        params![asset, invalid.as_blob()],
    )?;
    assert!(page(&mut store, query.query_id).is_err());
    let item_count: i64 =
        store
            .connection
            .query_row("SELECT COUNT(*) FROM source_query_items", [], |row| row.get(0))?;
    assert_eq!(item_count, 0);
    Ok(())
}

fn rename_location(store: &CatalogStore, location: Uuid, name: &str) -> Result<(), CatalogError> {
    let key = NativePathKey::from_relative_path(Path::new(name))?;
    store.connection.execute(
        "UPDATE asset_locations SET relative_path = ?2, relative_path_display = ?2, relative_path_key = ?3 WHERE location_id = ?1",
        params![location, name, key.as_blob()],
    )?;
    Ok(())
}

#[test]
fn paginated_rename_cycles_keep_selection_attached_to_each_catalogue_location() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    image(&store, root, "a.png", true)?;
    image(&store, root, "b.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    let before = page(&mut store, query.query_id)?.items;
    rename_location(&store, before[0].asset.location_key, "staging.png")?;
    rename_location(&store, before[1].asset.location_key, "a.png")?;
    rename_location(&store, before[0].asset.location_key, "b.png")?;
    let revision = store.source_query(query.query_id)?.revision;
    let selected = store.source_query_items(
        query.query_id,
        revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        &[before[0].item_id, before[1].item_id],
    )?;
    assert_eq!(selected[0].asset.location_key, before[0].asset.location_key);
    assert_eq!(selected[0].layout_index, 1);
    assert_eq!(selected[1].asset.location_key, before[1].asset.location_key);
    assert_eq!(selected[1].layout_index, 0);
    for (offset, original) in [(0, &before[1]), (1, &before[0])] {
        let after = store
            .source_query_page(
                query.query_id,
                revision,
                &BrowseClassificationFilter::default(),
                BrowseSort::default(),
                offset,
                1,
            )?
            .items
            .remove(0);
        assert_eq!(after.item_id, original.item_id);
        assert_eq!(after.asset.asset_id, original.asset.asset_id);
        assert_eq!(after.asset.location_key, original.asset.location_key);
    }
    store.quick_check()?;
    Ok(())
}

#[test]
fn failed_page_binding_rolls_back_all_item_identity_changes() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let root = source(&store, temporary.path())?;
    image(&store, root, "a.png", true)?;
    image(&store, root, "b.png", true)?;
    choose(&mut store, &[root])?;
    let query = store.create_source_query(&[root], 1)?;
    store.connection.execute_batch("CREATE TEMP TRIGGER fail_second_query_item BEFORE INSERT ON source_query_items
        WHEN (SELECT COUNT(*) FROM source_query_items) = 1 BEGIN SELECT RAISE(ABORT, 'injected binding failure'); END;")?;
    assert!(page(&mut store, query.query_id).is_err());
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM source_query_items", [], |row| row
                .get::<_, i64>(0))?,
        0
    );
    store
        .connection
        .execute_batch("DROP TRIGGER fail_second_query_item;")?;
    assert_eq!(page(&mut store, query.query_id)?.items.len(), 2);
    Ok(())
}

#[test]
fn natural_order_does_not_overflow_numeric_names_and_orders_unicode_case_consistently() {
    assert_eq!(natural_order("É2.png", "é10.png"), Ordering::Less);
    assert_eq!(natural_order("image0002.png", "IMAGE2.png"), Ordering::Equal);
    assert_eq!(
        natural_order(
            "image9999999999999999999999999999.png",
            "image10000000000000000000000000000.png"
        ),
        Ordering::Less
    );
}

#[test]
#[ignore = "optimized native FTS evidence; output and machine environment required"]
#[allow(
    clippy::too_many_lines,
    reason = "standalone benchmark records setup, samples and provenance together"
)]
fn optimized_source_search_report() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let output = std::path::PathBuf::from(std::env::var("INFINITE_VIEWER_SOURCE_SEARCH_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity required".into());
    }
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    if !output.starts_with(workspace.join("artifacts")) {
        return Err("output must belong to artifacts".into());
    }
    let minimum_samples = std::env::var("INFINITE_VIEWER_SEARCH_BENCH_SAMPLES")
        .ok()
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(20);
    if !(1..=100).contains(&minimum_samples) {
        return Err("sample minimum must be 1..100".into());
    }
    let phase = std::env::var("INFINITE_VIEWER_SEARCH_BENCH_PHASE").unwrap_or_else(|_| "after".to_owned());
    if !["before", "after"].contains(&phase.as_str()) {
        return Err("invalid benchmark phase".into());
    }
    let counts = std::env::var("INFINITE_VIEWER_SEARCH_BENCH_COUNTS")
        .unwrap_or_else(|_| "1000,10000,50000".to_owned())
        .split(',')
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()?;
    if counts.is_empty()
        || counts
            .iter()
            .any(|count| ![1_000, 10_000, 50_000].contains(count))
    {
        return Err("benchmark counts must be 1000,10000,50000".into());
    }
    let mut scenarios = Vec::new();
    for count in counts {
        eprintln!("source-search benchmark: preparing {count} items");
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let roots = (0..24)
            .map(|index| source(&store, &directory.path().join(format!("source-{index}"))))
            .collect::<Result<Vec<_>, _>>()?;
        for index in 0..count {
            search_image(
                &mut store,
                roots[index % roots.len()],
                &format!("image{index}.png"),
                index % 2 == 0,
            )?;
        }
        choose(&mut store, &roots)?;
        let header = store.create_source_query(&roots, 1)?;
        for (name, term, favorite_only) in [
            ("dense", "image".to_owned(), false),
            ("sparse", format!("image{}", count - 1), false),
            ("filtered", "image".to_owned(), true),
        ] {
            let filter = BrowseClassificationFilter {
                favorite_only,
                ..BrowseClassificationFilter::default()
            };
            let request = SourceQuerySearchRequest {
                query_id: header.query_id,
                expected_revision: header.revision,
                query: &term,
                filter: &filter,
                sort: BrowseSort::default(),
                offset: 0,
                limit: 40,
            };
            eprintln!("source-search benchmark: warming {name}-{count}");
            let first = store.search_source_query(request)?;
            assert!(first.items.len() <= 40);
            let started = Instant::now();
            let mut samples = Vec::new();
            for _ in 0..100 {
                let measured = Instant::now();
                std::hint::black_box(store.search_source_query(request)?);
                samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
                if samples.len() >= minimum_samples && started.elapsed() >= Duration::from_secs(2) {
                    break;
                }
            }
            let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
            samples.sort_by(f64::total_cmp);
            let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100).saturating_sub(1)];
            eprintln!(
                "source-search benchmark: {name}-{count}, {} samples, p95 {} ms",
                samples.len(),
                percentile(95)
            );
            scenarios.push(serde_json::json!({"name":format!("{name}-{count}-24-sources"), "itemCount":count,
                "sourceCount":24,"limit":40,"hitCount":first.total,"contextTotal":first.context_total,
                "p50Ms":percentile(50),"p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":samples.last(),
                "sampleCount":samples.len(),"durationMs":duration_ms,
                "scope":"warmed in-memory SQL FTS, deduplication, filters, global ordinals, bounded stable-ID binding and commit; excludes disk, IPC, decoding, GPU and frames"}));
        }
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let source_files = [
        "crates/catalog-store/src/lib.rs",
        "crates/catalog-store/src/assets.rs",
        "crates/catalog-store/src/canvas.rs",
        "crates/catalog-store/src/browse.rs",
        "crates/catalog-store/src/cache.rs",
        "crates/catalog-store/src/collections.rs",
        "crates/catalog-store/src/file_type.rs",
        "crates/catalog-store/src/geometry.rs",
        "crates/catalog-store/src/rename.rs",
        "crates/catalog-store/src/scan.rs",
        "crates/catalog-store/src/schema.rs",
        "crates/catalog-store/src/search.rs",
        "crates/catalog-store/src/storage.rs",
        "crates/catalog-store/src/source_query.rs",
        "crates/catalog-store/src/source_query/search.rs",
        "crates/catalog-store/src/source_query/tests.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for relative in source_files {
        fingerprint.update(relative.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(relative))?);
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-source-search","phase":phase,
        "releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,
        "sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"machine":machine,
        "generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "hostWorkloadsControlled":false,"minimumSamples":minimum_samples,"scenarios":scenarios,
        "qualification":"new aggregate search protocol; no comparable historical report, no frame or release qualification, existing budgets unchanged"});
    std::fs::create_dir_all(output.parent().ok_or("missing output parent")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

#[test]
#[ignore = "optimized native selection reconciliation; output and machine environment required"]
#[allow(
    clippy::too_many_lines,
    reason = "standalone benchmark keeps its synthetic setup, samples and provenance together"
)]
fn optimized_source_selection_report() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let output = std::path::PathBuf::from(std::env::var("INFINITE_VIEWER_SOURCE_SELECTION_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() {
        return Err("machine identity required".into());
    }
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    if !output.starts_with(workspace.join("artifacts")) {
        return Err("output must belong to artifacts".into());
    }
    let mut scenarios = Vec::new();
    for count in [1_000, 10_000, 50_000] {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let roots = (0..24)
            .map(|index| source(&store, &directory.path().join(format!("source-{index}"))))
            .collect::<Result<Vec<_>, _>>()?;
        for index in 0..count {
            image(
                &store,
                roots[index % roots.len()],
                &format!("image{index}.png"),
                false,
            )?;
        }
        choose(&mut store, &roots)?;
        let header = store.create_source_query(&roots, 1)?;
        let filter = BrowseClassificationFilter::default();
        let layout =
            store.source_query_layout(header.query_id, header.revision, &filter, BrowseSort::default())?;
        for selection_count in [1, 512, count] {
            let ids = layout
                .items
                .iter()
                .rev()
                .take(selection_count)
                .map(|item| item.item_id)
                .collect::<Vec<_>>();
            let request = SourceQuerySelectionRequest {
                query_id: header.query_id,
                expected_revision: header.revision,
                filter: &filter,
                sort: BrowseSort::default(),
                selected_item_ids: &ids,
                active_item_id: Some(ids[0]),
                selection_anchor_item_id: ids.last().copied(),
                fallback_index: Some(count - 1),
            };
            assert_eq!(
                store
                    .reconcile_source_query_selection(request)?
                    .selected_item_ids
                    .len(),
                selection_count
            );
            let started = Instant::now();
            let mut samples = Vec::new();
            for _ in 0..100 {
                let measured = Instant::now();
                let result = store.reconcile_source_query_selection(request)?;
                assert_eq!(result.selected_item_ids.len(), selection_count);
                std::hint::black_box(result);
                samples.push(measured.elapsed().as_secs_f64() * 1_000.0);
                if samples.len() >= 20 && started.elapsed() >= Duration::from_secs(2) {
                    break;
                }
            }
            let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
            samples.sort_by(f64::total_cmp);
            let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("selection-{selection_count}-from-{count}-24-sources"),
                "itemCount":count,"sourceCount":24,"selectionCount":selection_count,"p50Ms":percentile(50),
                "p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration_ms,
                "scope":"native complete view, stable-ID bindings, saved membership/active/anchor reconciliation; warmed synthetic in-memory catalogue, no files, IPC, storage, decode, GPU or frame"}));
        }
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let files = [
        "crates/catalog-store/src/lib.rs",
        "crates/catalog-store/src/assets.rs",
        "crates/catalog-store/src/canvas.rs",
        "crates/catalog-store/src/browse.rs",
        "crates/catalog-store/src/cache.rs",
        "crates/catalog-store/src/collections.rs",
        "crates/catalog-store/src/file_type.rs",
        "crates/catalog-store/src/geometry.rs",
        "crates/catalog-store/src/rename.rs",
        "crates/catalog-store/src/scan.rs",
        "crates/catalog-store/src/schema.rs",
        "crates/catalog-store/src/search.rs",
        "crates/catalog-store/src/storage.rs",
        "crates/catalog-store/src/source_query.rs",
        "crates/catalog-store/src/source_query/selection.rs",
        "crates/catalog-store/src/source_query/tests.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for name in files {
        fingerprint.update(name.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(name))?);
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"source-selection-reconciliation","phase":"after","releaseBuild":true,
        "machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":files,
        "sourceFingerprint":format!("{:x}",fingerprint.finalize()),"hostWorkloadsControlled":false,"scenarios":scenarios,
        "generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "qualification":"new metadata-only reconciliation; no comparable historical report; excludes end-to-end restart and frame latency, no existing budget changed"});
    std::fs::create_dir_all(output.parent().ok_or("missing parent")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
