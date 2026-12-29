use super::{
    AssetClassificationUpdate, AssetLocationRecord, AssetRecord, BrowseAssetRecord,
    BrowseClassificationFilter, BrowsePage, BrowseSort, BrowseSortDirection, BrowseSortField,
    CacheEntryRecord, CanvasRect, CatalogError, CatalogStore, CatalogStoreConfig,
    FileTypeDetectionPublishStatus, RootRecord, SearchBrowseScope, SearchDocument, UserRenameOperation,
    UserRenameOperationAction, UserRenameOperationCursor, assets::MAX_ASSET_NOTE_CHARS,
    file_type::claimed_extension_for_relative_path, schema::BROWSE_MIGRATION_VERSION,
    schema::CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION, schema::CANVAS_BOARDS_MIGRATION_VERSION,
    schema::CORE_MIGRATION_VERSION, schema::CURRENT_SCHEMA_VERSION,
    schema::FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION, schema::FTS5_MIGRATION_VERSION,
    schema::LOCATION_OWNER_INDEX_MIGRATION_VERSION, schema::NativePathMigrationStep,
    schema::RENAME_JOURNAL_MIGRATION_VERSION, schema::RENAME_LINEAGE_MIGRATION_VERSION,
    schema::SCAN_LEASE_MIGRATION_VERSION, schema::SCAN_SCOPE_MIGRATION_VERSION,
    schema::SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION, schema::SNAPSHOT_STAGING_MIGRATION_VERSION,
    schema::SOURCE_QUERY_MIGRATION_VERSION, schema::acquire_catalog_open_lock, schema::apply_migration,
    schema::apply_migrations_with_hook, schema::apply_native_path_migration,
    schema::apply_snapshot_staging_migration, schema::catalog_open_lock_path, schema::configure_connection,
};
#[cfg(unix)]
use super::{
    ReconciliationError, rename::RenameCatalogCommitBoundary, rename::commit_published_rename_with_hook,
};
use atlas_file_type_core::{
    ConfidenceScore, DetectionCancellation, DetectionDecision, DetectorDescriptor, DetectorErrorKind,
    FakeDetectionResponse, FakeFileTypeDetector, FileTypeCandidate, FileTypeDetectionOutcome,
    FileTypeDetectionRequest, FileTypeDetectionRunner, FileTypeDetectionRunnerConfig,
};
use atlas_geometry_core::{GeometryEdit, NormalizedRect};
use atlas_library_scanner::{ObservedPath, ScanReport, ScannedAsset};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
#[cfg(unix)]
use atlas_native_file_id::{NativeFileIdProbe, probe_path};
use atlas_native_path_key::NativePathKey;
#[cfg(unix)]
use atlas_rename_core::{
    NativeTimestamp, PreparedRenameEntry, PreparedRenameOperation, RenameFingerprint, RenameJournalError,
    TransitionKind,
};
use atlas_rename_core::{RenameEntryState, RenameOperationLineage, RenameOperationState};
use fs2::FileExt;
use rusqlite::{Connection, OptionalExtension, params};
#[cfg(unix)]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use uuid::Uuid;

fn test_absolute_root(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        Path::new(r"C:\").join(name)
    }
    #[cfg(not(windows))]
    {
        Path::new("/").join(name)
    }
}

fn browse_location_key(store: &CatalogStore, root_id: Uuid, asset_id: Uuid) -> Result<Uuid, CatalogError> {
    store
        .list_browse_assets(root_id, 0, 10)?
        .assets
        .into_iter()
        .find(|asset| asset.asset_id == asset_id)
        .map(|asset| asset.location_key)
        .ok_or(CatalogError::AssetNotFound(asset_id))
}

#[test]
fn set_asset_missing_updates_only_an_existing_row() -> Result<(), CatalogError> {
    let store = CatalogStore::open_in_memory(false)?;
    let asset_id = Uuid::new_v4();
    store.upsert_asset(&test_asset(asset_id))?;
    assert!(store.set_asset_missing(asset_id, true, 10)?);
    assert!(store.set_asset_missing(asset_id, false, 11)?);
    assert!(!store.set_asset_missing(Uuid::new_v4(), true, 12)?);
    Ok(())
}

#[test]
fn most_recent_library_root_tracks_the_latest_completed_scan() -> Result<(), CatalogError> {
    let store = CatalogStore::open_in_memory(false)?;
    assert_eq!(store.most_recent_library_root()?, None);

    let first = RootRecord {
        id: Uuid::new_v4(),
        path: test_absolute_root("recent-first"),
        volume_id: None,
        created_at: 1,
    };
    let second = RootRecord {
        id: Uuid::new_v4(),
        path: test_absolute_root("recent-second"),
        volume_id: None,
        created_at: 2,
    };
    store.upsert_root(&first)?;
    store.upsert_root(&second)?;
    store.connection.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
         ) VALUES (?1, 10, 20, 1, 0), (?2, 20, 30, 1, 0)",
        params![first.id, second.id],
    )?;

    assert_eq!(
        store.most_recent_library_root()?,
        Some(super::RecentLibraryRoot {
            id: second.id,
            path: second.path.clone(),
        })
    );
    store.connection.execute(
        "UPDATE root_scan_state SET last_scan_completed_at = 40 WHERE root_id = ?1",
        [first.id],
    )?;
    assert_eq!(
        store.most_recent_library_root()?,
        Some(super::RecentLibraryRoot {
            id: first.id,
            path: first.path.clone(),
        })
    );
    assert_eq!(
        store.recent_library_roots(2)?,
        vec![
            super::LibraryRootSummary {
                id: first.id,
                path: first.path,
                total: 0,
            },
            super::LibraryRootSummary {
                id: second.id,
                path: second.path,
                total: 0,
            },
        ]
    );
    assert!(store.recent_library_roots(0)?.is_empty());
    Ok(())
}

fn test_asset(id: Uuid) -> AssetRecord {
    AssetRecord {
        id,
        content_hash: Some("blake3:test-asset".to_owned()),
        media_type: "image/jpeg".to_owned(),
        width: Some(6000),
        height: Some(4000),
        captured_at: Some(1_767_225_600_000),
        rating: 4,
        favorite: true,
        label: Some("yellow".to_owned()),
        missing: false,
        geometry_revision: 2,
        created_at: 1,
        updated_at: 2,
    }
}

fn insert_rename_operation(
    connection: &Connection,
    operation_id: Uuid,
    root_id: Uuid,
    state: RenameOperationState,
) -> Result<(), rusqlite::Error> {
    insert_rename_operation_with_lineage(
        connection,
        operation_id,
        root_id,
        state,
        RenameOperationLineage::Forward,
    )
}

fn insert_v11_rename_operation(
    connection: &Connection,
    operation_id: Uuid,
    root_id: Uuid,
    state: RenameOperationState,
) -> Result<(), rusqlite::Error> {
    connection.execute(
        "INSERT INTO rename_operations (
           operation_id, root_id, plan_hash, analysis_hash, state, entry_count,
           revision, failure_code, created_at_ms, updated_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 0, NULL, 10, 10)",
        params![
            operation_id,
            root_id,
            vec![0x11_u8; 32],
            vec![0x22_u8; 32],
            state.storage_code(),
        ],
    )?;
    Ok(())
}

fn insert_rename_operation_with_lineage(
    connection: &Connection,
    operation_id: Uuid,
    root_id: Uuid,
    state: RenameOperationState,
    lineage: RenameOperationLineage,
) -> Result<(), rusqlite::Error> {
    connection.execute(
        "INSERT INTO rename_operations (
           operation_id, root_id, operation_kind, parent_operation_id,
           plan_hash, analysis_hash, state, entry_count,
           revision, failure_code, created_at_ms, updated_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 0, NULL, 10, 10)",
        params![
            operation_id,
            root_id,
            lineage.storage_code(),
            lineage.parent_operation_id(),
            vec![0x11_u8; 32],
            vec![0x22_u8; 32],
            state.storage_code(),
        ],
    )?;
    Ok(())
}

fn prepare_v11_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
    let mut connection = Connection::open(database_path)?;
    configure_connection(&connection, false)?;
    connection.execute_batch(
        "CREATE TABLE schema_migrations (
           version INTEGER PRIMARY KEY NOT NULL,
           applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
         ) STRICT;",
    )?;
    for (version, sql) in [
        (
            CORE_MIGRATION_VERSION,
            include_str!("../migrations/0001_core.sql"),
        ),
        (
            BROWSE_MIGRATION_VERSION,
            include_str!("../migrations/0003_browse.sql"),
        ),
        (4, include_str!("../migrations/0004_search_join.sql")),
        (5, include_str!("../migrations/0005_search_layout.sql")),
        (
            SCAN_LEASE_MIGRATION_VERSION,
            include_str!("../migrations/0006_scan_leases.sql"),
        ),
    ] {
        apply_migration(&mut connection, version, sql)?;
    }
    apply_native_path_migration(&mut connection, &mut |_| Ok(()))?;
    apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
    apply_migration(
        &mut connection,
        LOCATION_OWNER_INDEX_MIGRATION_VERSION,
        include_str!("../migrations/0009_asset_location_owner_index.sql"),
    )?;
    apply_migration(
        &mut connection,
        CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        include_str!("../migrations/0010_cache_source_fingerprint.sql"),
    )?;
    apply_migration(
        &mut connection,
        RENAME_JOURNAL_MIGRATION_VERSION,
        include_str!("../migrations/0011_rename_journal.sql"),
    )?;
    Ok(connection)
}

fn prepare_v12_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
    let mut connection = prepare_v11_catalog(database_path)?;
    apply_migration(
        &mut connection,
        RENAME_LINEAGE_MIGRATION_VERSION,
        include_str!("../migrations/0012_rename_lineage.sql"),
    )?;
    Ok(connection)
}

fn prepare_v13_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
    let mut connection = prepare_v12_catalog(database_path)?;
    apply_migration(
        &mut connection,
        SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        include_str!("../migrations/0013_scan_source_fingerprint.sql"),
    )?;
    Ok(connection)
}

pub fn prepare_v14_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
    let mut connection = prepare_v13_catalog(database_path)?;
    apply_migration(
        &mut connection,
        FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
        include_str!("../migrations/0014_file_type_detection_cache.sql"),
    )?;
    Ok(connection)
}

fn insert_rename_entry(
    connection: &Connection,
    operation_id: Uuid,
    state: RenameEntryState,
) -> Result<(), rusqlite::Error> {
    connection.execute(
        "INSERT INTO rename_entries (
           operation_id, entry_index, publish_order, asset_id, location_id,
           source_path_key, target_path_key, staging_path_key, source_file_id_key,
           source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
           transition_kind, depends_on_location_id, cycle_ordinal, state, updated_at_ms
         ) VALUES (
           ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04',
           5, 6, 7, 'rename', NULL, NULL, ?4, 10
         )",
        params![
            operation_id,
            Uuid::from_u128(operation_id.as_u128().wrapping_add(1)),
            Uuid::from_u128(operation_id.as_u128().wrapping_add(2)),
            state.storage_code(),
        ],
    )?;
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "the redacted-history fixture makes every persisted status field explicit"
)]
fn insert_user_rename_operation(
    connection: &Connection,
    operation_id: Uuid,
    root_id: Uuid,
    state: RenameOperationState,
    entry_state: RenameEntryState,
    lineage: RenameOperationLineage,
    revision: u64,
    created_at_ms: i64,
    updated_at_ms: i64,
    failure_code: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    connection.execute(
        "INSERT INTO rename_operations (
           operation_id, root_id, operation_kind, parent_operation_id,
           plan_hash, analysis_hash, state, entry_count,
           revision, failure_code, created_at_ms, updated_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10, ?11)",
        params![
            operation_id,
            root_id,
            lineage.storage_code(),
            lineage.parent_operation_id(),
            vec![0x11_u8; 32],
            vec![0x22_u8; 32],
            state.storage_code(),
            i64::try_from(revision)?,
            failure_code,
            created_at_ms,
            updated_at_ms,
        ],
    )?;
    let has_post_fingerprint = matches!(
        entry_state,
        RenameEntryState::Published | RenameEntryState::Catalogued | RenameEntryState::Completed
    );
    connection.execute(
        "INSERT INTO rename_entries (
           operation_id, entry_index, publish_order, asset_id, location_id,
           source_path_key, target_path_key, staging_path_key, source_file_id_key,
           source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
           transition_kind, depends_on_location_id, cycle_ordinal, state,
           post_file_id_key, post_byte_size, post_modified_at_seconds,
           post_modified_at_nanoseconds, failure_code, updated_at_ms
         ) VALUES (
           ?1, 0, 0, ?2, ?3, ?4, ?5, ?6, X'04',
           5, 6, 7, 'rename', NULL, NULL, ?7,
           ?8, ?9, ?10, ?11, NULL, ?12
         )",
        params![
            operation_id,
            Uuid::from_u128(operation_id.as_u128().wrapping_add(1)),
            Uuid::from_u128(operation_id.as_u128().wrapping_add(2)),
            b"/private/source-name.jpg".as_slice(),
            b"/private/target-name.jpg".as_slice(),
            b"/private/staging-name.jpg".as_slice(),
            entry_state.storage_code(),
            has_post_fingerprint.then_some(vec![0x44_u8]),
            has_post_fingerprint.then_some(50_i64),
            has_post_fingerprint.then_some(60_i64),
            has_post_fingerprint.then_some(70_i64),
            updated_at_ms,
        ],
    )?;
    Ok(())
}

fn required_user_rename_operation(
    store: &CatalogStore,
    root_id: Uuid,
    operation_id: Uuid,
) -> Result<UserRenameOperation, CatalogError> {
    store
        .rename_operation_status(root_id, operation_id)?
        .ok_or(CatalogError::MalformedRenameJournal)
}

#[test]
fn user_rename_history_is_root_scoped_and_stably_paginated() -> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    let root_id = Uuid::from_u128(0x100);
    let other_root_id = Uuid::from_u128(0x200);
    let newest_high_id = Uuid::from_u128(0x330);
    let newest_low_id = Uuid::from_u128(0x320);
    let oldest_id = Uuid::from_u128(0x310);
    let other_root_operation_id = Uuid::from_u128(0x400);
    for (operation_id, operation_root_id, revision, created_at_ms, updated_at_ms) in [
        (newest_low_id, root_id, 3, 30, 35),
        (oldest_id, root_id, 4, 20, 21),
        (other_root_operation_id, other_root_id, 5, 40, 41),
        (newest_high_id, root_id, 6, 30, 31),
    ] {
        insert_user_rename_operation(
            &store.connection,
            operation_id,
            operation_root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Forward,
            revision,
            created_at_ms,
            updated_at_ms,
            None,
        )?;
    }

    let first_page = store.list_user_rename_operations(root_id, None, 2)?;
    assert_eq!(
        first_page
            .operations
            .iter()
            .map(|operation| operation.operation_id)
            .collect::<Vec<_>>(),
        vec![newest_high_id, newest_low_id]
    );
    assert_eq!(first_page.operations[0].revision, 6);
    let cursor = first_page
        .next_cursor
        .ok_or(CatalogError::MalformedRenameJournal)?;
    let cursor_token = cursor.encode_token();
    assert_eq!(
        UserRenameOperationCursor::decode_token(root_id, &cursor_token)?,
        cursor
    );
    assert!(matches!(
        UserRenameOperationCursor::decode_token(other_root_id, &cursor_token),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    for malformed in [
        "",
        "ivr2_0000",
        "ivr1_00",
        "ivr1_zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
    ] {
        assert!(matches!(
            UserRenameOperationCursor::decode_token(root_id, malformed),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
    }
    for malformed_cursor in [
        UserRenameOperationCursor {
            root_id,
            created_at_ms: -1,
            operation_id: newest_low_id,
        },
        UserRenameOperationCursor {
            root_id,
            created_at_ms: 30,
            operation_id: Uuid::nil(),
        },
    ] {
        assert!(matches!(
            UserRenameOperationCursor::decode_token(root_id, &malformed_cursor.encode_token()),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        assert!(matches!(
            store.list_user_rename_operations(root_id, Some(malformed_cursor), 1),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
    }

    // Checkpoint timestamps are mutable. Moving the unseen operation after page one must not
    // make it disappear because the cursor is based on immutable creation evidence.
    store.connection.execute(
        "UPDATE rename_operations SET updated_at_ms = 100 WHERE operation_id = ?1",
        [oldest_id],
    )?;
    let second_page = store.list_user_rename_operations(root_id, Some(cursor), 2)?;
    assert_eq!(second_page.operations.len(), 1);
    assert_eq!(second_page.operations[0].operation_id, oldest_id);
    assert_eq!(second_page.operations[0].updated_at_ms, 100);
    assert!(second_page.next_cursor.is_none());

    assert!(
        store
            .rename_operation_status(other_root_id, newest_high_id)?
            .is_none()
    );
    assert_eq!(
        required_user_rename_operation(&store, root_id, newest_high_id)?.operation_id,
        newest_high_id
    );
    assert!(matches!(
        store.list_user_rename_operations(root_id, None, 0),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    assert!(matches!(
        store.list_user_rename_operations(root_id, None, 101),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    assert!(matches!(
        store.list_user_rename_operations(other_root_id, Some(cursor), 1),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    assert!(matches!(
        store.rename_operation_status(Uuid::nil(), newest_high_id),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    assert!(matches!(
        store.rename_operation_status(root_id, Uuid::nil()),
        Err(CatalogError::InvalidRenameOperationQuery)
    ));
    Ok(())
}

#[test]
fn user_rename_history_derives_only_safe_actions() -> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    let completed_root_id = Uuid::from_u128(0x500);
    let completed_forward_id = Uuid::from_u128(0x510);
    insert_user_rename_operation(
        &store.connection,
        completed_forward_id,
        completed_root_id,
        RenameOperationState::Completed,
        RenameEntryState::Completed,
        RenameOperationLineage::Forward,
        7,
        10,
        20,
        None,
    )?;
    assert_eq!(
        required_user_rename_operation(&store, completed_root_id, completed_forward_id)?.action,
        UserRenameOperationAction::Undo
    );
    let completed_undo_id = Uuid::from_u128(0x520);
    insert_user_rename_operation(
        &store.connection,
        completed_undo_id,
        completed_root_id,
        RenameOperationState::Completed,
        RenameEntryState::Completed,
        RenameOperationLineage::Undo {
            parent_operation_id: completed_forward_id,
        },
        8,
        30,
        40,
        None,
    )?;
    assert_eq!(
        required_user_rename_operation(&store, completed_root_id, completed_forward_id)?.action,
        UserRenameOperationAction::None
    );
    assert_eq!(
        required_user_rename_operation(&store, completed_root_id, completed_undo_id)?.action,
        UserRenameOperationAction::None
    );

    for (index, (state, entry_state, expected_action, failure_code)) in [
        (
            RenameOperationState::Prepared,
            RenameEntryState::Planned,
            UserRenameOperationAction::Resume,
            None,
        ),
        (
            RenameOperationState::Staging,
            RenameEntryState::Staged,
            UserRenameOperationAction::Resume,
            None,
        ),
        (
            RenameOperationState::Publishing,
            RenameEntryState::Published,
            UserRenameOperationAction::Resume,
            None,
        ),
        (
            RenameOperationState::CatalogPending,
            RenameEntryState::Catalogued,
            UserRenameOperationAction::Resume,
            None,
        ),
        (
            RenameOperationState::RollingBack,
            RenameEntryState::RollingBack,
            UserRenameOperationAction::Resume,
            None,
        ),
        (
            RenameOperationState::NeedsAttention,
            RenameEntryState::NeedsAttention,
            UserRenameOperationAction::ReviewRoot,
            Some("recovery_conflict"),
        ),
        (
            RenameOperationState::Staging,
            RenameEntryState::Staged,
            UserRenameOperationAction::None,
            Some("private_failure"),
        ),
        (
            RenameOperationState::Staging,
            RenameEntryState::NeedsAttention,
            UserRenameOperationAction::None,
            None,
        ),
        (
            RenameOperationState::Cancelled,
            RenameEntryState::Cancelled,
            UserRenameOperationAction::None,
            None,
        ),
        (
            RenameOperationState::RolledBack,
            RenameEntryState::RolledBack,
            UserRenameOperationAction::None,
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let root_id = Uuid::from_u128(0x600 + index as u128);
        let operation_id = Uuid::from_u128(0x700 + index as u128);
        insert_user_rename_operation(
            &store.connection,
            operation_id,
            root_id,
            state,
            entry_state,
            RenameOperationLineage::Forward,
            index as u64,
            50,
            60,
            failure_code,
        )?;
        let status = required_user_rename_operation(&store, root_id, operation_id)?;
        assert_eq!(status.action, expected_action, "unexpected action for {state:?}");
        let redacted_debug = format!("{status:?}");
        assert!(!redacted_debug.contains("private_failure"));
        assert!(!redacted_debug.contains("source-name"));
        assert!(!redacted_debug.contains("target-name"));
    }

    Ok(())
}

#[test]
fn cancelled_or_rolled_back_undo_does_not_block_a_new_undo() -> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    for (terminal_child_state, child_entry_state) in [
        (RenameOperationState::Cancelled, RenameEntryState::Cancelled),
        (RenameOperationState::RolledBack, RenameEntryState::RolledBack),
    ] {
        let root_id = Uuid::new_v4();
        let parent_operation_id = Uuid::new_v4();
        insert_user_rename_operation(
            &store.connection,
            parent_operation_id,
            root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Forward,
            1,
            70,
            80,
            None,
        )?;
        let child_operation_id = Uuid::new_v4();
        insert_user_rename_operation(
            &store.connection,
            child_operation_id,
            root_id,
            terminal_child_state,
            child_entry_state,
            RenameOperationLineage::Undo { parent_operation_id },
            1,
            90,
            100,
            None,
        )?;
        assert_eq!(
            required_user_rename_operation(&store, root_id, parent_operation_id)?.action,
            UserRenameOperationAction::Undo
        );
    }
    Ok(())
}

#[test]
fn migrated_legacy_rename_history_is_visible_but_not_actionable() -> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("legacy-history.sqlite3");
    let root_id = Uuid::new_v4();
    let operation_id = Uuid::new_v4();
    {
        let connection = prepare_v11_catalog(&database_path)?;
        insert_v11_rename_operation(
            &connection,
            operation_id,
            root_id,
            RenameOperationState::Completed,
        )?;
        insert_rename_entry(&connection, operation_id, RenameEntryState::Completed)?;
        connection.execute(
            "UPDATE rename_entries
             SET post_file_id_key = X'04', post_byte_size = 5,
                 post_modified_at_seconds = 6, post_modified_at_nanoseconds = 7
             WHERE operation_id = ?1",
            [operation_id],
        )?;
    }
    let store = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    let status = required_user_rename_operation(&store, root_id, operation_id)?;
    assert_eq!(status.lineage, RenameOperationLineage::Legacy);
    assert_eq!(status.action, UserRenameOperationAction::None);
    assert_eq!(status.revision, 0);
    Ok(())
}

#[test]
fn user_rename_history_fails_closed_on_duplicate_or_malformed_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    let duplicate_root_id = Uuid::new_v4();
    let parent_operation_id = Uuid::new_v4();
    insert_user_rename_operation(
        &store.connection,
        parent_operation_id,
        duplicate_root_id,
        RenameOperationState::Completed,
        RenameEntryState::Completed,
        RenameOperationLineage::Forward,
        1,
        10,
        20,
        None,
    )?;
    store
        .connection
        .execute_batch("DROP INDEX rename_operations_live_undo_parent_unique;")?;
    for created_at_ms in [30, 40] {
        insert_user_rename_operation(
            &store.connection,
            Uuid::new_v4(),
            duplicate_root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Undo { parent_operation_id },
            1,
            created_at_ms,
            created_at_ms + 1,
            None,
        )?;
    }
    assert!(matches!(
        store.rename_operation_status(duplicate_root_id, parent_operation_id),
        Err(CatalogError::MalformedRenameJournal)
    ));

    let mismatch_root_id = Uuid::new_v4();
    let mismatch_operation_id = Uuid::new_v4();
    insert_user_rename_operation(
        &store.connection,
        mismatch_operation_id,
        mismatch_root_id,
        RenameOperationState::Prepared,
        RenameEntryState::Published,
        RenameOperationLineage::Forward,
        0,
        50,
        60,
        None,
    )?;
    assert!(matches!(
        store.rename_operation_status(mismatch_root_id, mismatch_operation_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    assert!(matches!(
        store.list_user_rename_operations(mismatch_root_id, None, 10),
        Err(CatalogError::MalformedRenameJournal)
    ));

    let invalid_failure_root_id = Uuid::new_v4();
    let invalid_failure_operation_id = Uuid::new_v4();
    insert_user_rename_operation(
        &store.connection,
        invalid_failure_operation_id,
        invalid_failure_root_id,
        RenameOperationState::NeedsAttention,
        RenameEntryState::NeedsAttention,
        RenameOperationLineage::Forward,
        1,
        70,
        80,
        Some("Not/A-Stable-Code"),
    )?;
    assert!(matches!(
        store.rename_operation_status(invalid_failure_root_id, invalid_failure_operation_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    Ok(())
}

#[cfg(unix)]
pub fn prepared_operation_for_single_location(
    store: &CatalogStore,
    _directory: &Path,
    operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedRenameOperation, Box<dyn std::error::Error>> {
    let page = legacy_v16_browse_fixture(
        store,
        store.connection.query_row(
            "SELECT id FROM roots ORDER BY created_at DESC LIMIT 1",
            [],
            |row| row.get(0),
        )?,
    )?;
    let asset = page.assets.first().ok_or("missing test asset")?;
    let source_path = store
        .resolve_native_location(asset.asset_id, asset.location_key)?
        .path;
    let parent = source_path.parent().ok_or("source has no parent")?;
    let source_key = NativePathKey::from_absolute_path(&source_path)?;
    let target_key = NativePathKey::from_absolute_path(&parent.join("after.png"))?;
    let staging_key = NativePathKey::from_absolute_path(&parent.join(".iv-rename-stage-0001"))?;
    let probe = match probe_path(&source_path)? {
        NativeFileIdProbe::Supported(file_id) => file_id,
        NativeFileIdProbe::Unsupported(_) => return Err("native file ID unavailable".into()),
    };
    let modified_at_ms = store.connection.query_row(
        "SELECT modified_at FROM asset_locations WHERE location_id = ?1",
        [asset.location_key],
        |row| row.get::<_, i64>(0),
    )?;
    let timestamp = NativeTimestamp::new(
        modified_at_ms.div_euclid(1_000),
        u32::try_from(modified_at_ms.rem_euclid(1_000))? * 1_000_000,
    )
    .ok_or("invalid timestamp")?;
    let fingerprint = RenameFingerprint::new(probe, std::fs::metadata(source_path)?.len(), timestamp);
    let entry = PreparedRenameEntry::new(
        asset.asset_id,
        asset.location_key,
        source_key,
        target_key,
        staging_key,
        fingerprint,
        TransitionKind::Rename,
        None,
        None,
        0,
    );
    Ok(PreparedRenameOperation::new(
        operation_id,
        asset.root_id,
        [0x31; 32],
        [0x42; 32],
        created_at_ms,
        vec![entry],
    )?)
}

#[cfg(unix)]
fn rename_journal_store_fixture() -> Result<(tempfile::TempDir, CatalogStore), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(7, 5, Rgba([11_u8, 23, 37, 255]))
        .save_with_format(directory.path().join("before.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    Ok((directory, store))
}

#[cfg(unix)]
fn checkpoint_operation_to_catalog_pending(
    store: &mut CatalogStore,
    operation: &PreparedRenameOperation,
) -> Result<u64, CatalogError> {
    store.prepare_rename_operation(operation)?;
    let mut revision = store.transition_rename_operation(
        operation.operation_id(),
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        101,
        None,
    )?;
    for (entry_index, entry) in operation.entries().iter().enumerate() {
        revision = store.checkpoint_rename_entry(
            operation.operation_id(),
            entry_index,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            102,
            None,
            None,
        )?;
        let _ = entry;
    }
    revision = store.transition_rename_operation(
        operation.operation_id(),
        revision,
        RenameOperationState::Staging,
        RenameOperationState::Publishing,
        103,
        None,
    )?;
    for (entry_index, entry) in operation.entries().iter().enumerate() {
        revision = store.checkpoint_rename_entry(
            operation.operation_id(),
            entry_index,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            104,
            Some(entry.source_fingerprint()),
            None,
        )?;
    }
    store.transition_rename_operation(
        operation.operation_id(),
        revision,
        RenameOperationState::Publishing,
        RenameOperationState::CatalogPending,
        105,
        None,
    )
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_round_trips_and_checkpoints_optimistically()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation_id = Uuid::new_v4();
    let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
    store.prepare_rename_operation(&operation)?;
    assert_eq!(
        store.rename_operation_plan_hash(operation_id)?,
        Some(operation.plan_hash())
    );
    assert_eq!(store.rename_operation_plan_hash(Uuid::new_v4())?, None);
    assert_eq!(
        store.rename_operation_location_ids(operation.root_id(), operation_id)?,
        Some(vec![operation.entries()[0].location_id()])
    );
    assert_eq!(
        store.rename_operation_location_ids(Uuid::new_v4(), operation_id)?,
        None
    );
    assert_eq!(
        store.rename_operation_location_ids(operation.root_id(), Uuid::new_v4())?,
        None
    );

    let loaded = store.load_unresolved_rename_operations()?;
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].operation_id, operation_id);
    assert_eq!(loaded[0].state, RenameOperationState::Prepared);
    assert_eq!(loaded[0].revision, 0);
    assert_eq!(loaded[0].entries.len(), 1);
    assert_eq!(loaded[0].entries[0].state, RenameEntryState::Planned);
    assert_eq!(
        loaded[0].entries[0].source_path,
        *operation.entries()[0].source_path()
    );

    let revision = store.transition_rename_operation(
        operation_id,
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        101,
        None,
    )?;
    assert_eq!(revision, 1);
    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::Staging,
        RenameEntryState::Planned,
        RenameEntryState::Staged,
        102,
        None,
        None,
    )?;
    assert_eq!(revision, 2);
    assert!(matches!(
        store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            103,
            None,
            None,
        ),
        Err(CatalogError::RenameCheckpointConflict { .. })
    ));

    let loaded = store.load_unresolved_rename_operations()?;
    assert_eq!(loaded[0].revision, 2);
    assert_eq!(loaded[0].entries[0].state, RenameEntryState::Staged);
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_requires_post_fingerprint_and_finishes_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation_id = Uuid::new_v4();
    let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
    store.prepare_rename_operation(&operation)?;
    let revision = store.transition_rename_operation(
        operation_id,
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        101,
        None,
    )?;
    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::Staging,
        RenameEntryState::Planned,
        RenameEntryState::Staged,
        102,
        None,
        None,
    )?;
    let revision = store.transition_rename_operation(
        operation_id,
        revision,
        RenameOperationState::Staging,
        RenameOperationState::Publishing,
        103,
        None,
    )?;
    assert!(matches!(
        store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            104,
            None,
            None,
        ),
        Err(CatalogError::RenameJournal(
            RenameJournalError::MissingPostFingerprint
        ))
    ));
    let source = operation.entries()[0].source_fingerprint();
    let changed = RenameFingerprint::new(
        source.file_id().clone(),
        source.byte_size() + 1,
        source.modified_at(),
    );
    assert!(matches!(
        store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            104,
            Some(&changed),
            None,
        ),
        Err(CatalogError::RenameJournal(
            RenameJournalError::PostFingerprintChanged
        ))
    ));
    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::Publishing,
        RenameEntryState::Staged,
        RenameEntryState::Published,
        104,
        Some(source),
        None,
    )?;
    let revision = store.transition_rename_operation(
        operation_id,
        revision,
        RenameOperationState::Publishing,
        RenameOperationState::CatalogPending,
        105,
        None,
    )?;
    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::CatalogPending,
        RenameEntryState::Published,
        RenameEntryState::Catalogued,
        106,
        None,
        None,
    )?;
    assert_eq!(
        store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::CatalogPending,
            RenameOperationState::Completed,
            107,
            None,
        )?,
        7
    );
    assert!(store.load_unresolved_rename_operations()?.is_empty());
    let states = store.connection.query_row(
        "SELECT operations.state, entries.state FROM rename_operations AS operations
         JOIN rename_entries AS entries USING(operation_id) WHERE operations.operation_id = ?1",
        [operation_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    assert_eq!(states, ("completed".to_owned(), "completed".to_owned()));
    let evidence = store
        .completed_rename_operation_evidence(operation_id)?
        .ok_or("completed rename evidence missing")?;
    assert_eq!(evidence.lineage, RenameOperationLineage::Forward);
    assert_eq!(evidence.entries.len(), 1);
    assert_eq!(evidence.entries[0].state, RenameEntryState::Completed);
    assert_eq!(evidence.entries[0].post_fingerprint.as_ref(), Some(source));

    store.connection.execute(
        "UPDATE rename_entries
         SET post_file_id_key = NULL, post_byte_size = NULL,
             post_modified_at_seconds = NULL, post_modified_at_nanoseconds = NULL
         WHERE operation_id = ?1",
        [operation_id],
    )?;
    assert!(matches!(
        store.completed_rename_operation_evidence(operation_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_catalog_commit_preserves_identity_edits_cache_and_search_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    let entry = &operation.entries()[0];
    store.update_asset_classification(entry.asset_id(), 5, true, Some("yellow"), 20)?;
    store.rotate_asset(entry.asset_id(), true, 21)?;
    store.replace_search_document(&SearchDocument {
        asset_id: entry.asset_id(),
        file_name: "before.png".to_owned(),
        path: "before.png".to_owned(),
        tags: "keep-catalog-tag".to_owned(),
        metadata: "keep-catalog-note".to_owned(),
    })?;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "rename-catalog-preview".to_owned(),
        asset_id: entry.asset_id(),
        representation: "preview".to_owned(),
        lod: 320,
        geometry_revision: 1,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("previews/rename-catalog.rgba"),
        byte_size: 64,
        source_location_key: Some(entry.location_id()),
        source_file_id_key: Some(entry.source_fingerprint().file_id().clone()),
        source_byte_size: Some(entry.source_fingerprint().byte_size()),
        source_modified_at_ms: Some(super::storage::timestamp_to_milliseconds(
            entry.source_fingerprint().modified_at(),
        )?),
        last_accessed_at: 21,
        created_at: 21,
    })?;
    let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;

    let completed_revision = store.commit_published_rename(operation.operation_id(), revision, 106)?;

    assert_eq!(completed_revision, revision + 1);
    assert!(store.load_unresolved_rename_operations()?.is_empty());
    let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
    assert_eq!(page.total, 1);
    assert_eq!(page.assets[0].asset_id, entry.asset_id());
    assert_eq!(page.assets[0].location_key, entry.location_id());
    assert_eq!(page.assets[0].relative_path, "after.png");
    assert_eq!(page.assets[0].rating, 5);
    assert!(page.assets[0].favorite);
    assert_eq!(page.assets[0].quarter_turns, 1);
    assert!(store.cache_entry_is_current(
        entry.asset_id(),
        entry.location_id(),
        "preview",
        Path::new("previews/rename-catalog.rgba"),
    )?);
    assert_eq!(
        store.connection.query_row(
            "SELECT modified_at_seconds, modified_at_nanoseconds
             FROM asset_locations WHERE location_id = ?1",
            [entry.location_id()],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
        )?,
        (
            entry.source_fingerprint().modified_at().seconds(),
            entry.source_fingerprint().modified_at().nanoseconds()
        )
    );
    assert_eq!(store.search_asset_ids("keep", 10)?, [entry.asset_id()]);
    assert_eq!(
        store.connection.query_row(
            "SELECT file_name, path, tags, metadata FROM asset_search WHERE asset_id = ?1",
            [entry.asset_id().to_string()],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            )),
        )?,
        (
            "after.png".to_owned(),
            "after.png".to_owned(),
            "keep-catalog-tag".to_owned(),
            "keep-catalog-note".to_owned(),
        )
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT operations.state, operations.revision, entries.state
             FROM rename_operations AS operations
             JOIN rename_entries AS entries USING(operation_id)
             WHERE operations.operation_id = ?1",
            [operation.operation_id()],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            )),
        )?,
        (
            "completed".to_owned(),
            i64::try_from(completed_revision)?,
            "completed".to_owned()
        )
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
fn add_overlapping_rename_alias(
    store: &CatalogStore,
    directory: &Path,
    entry: &PreparedRenameEntry,
) -> Result<(Uuid, Uuid, String), Box<dyn std::error::Error>> {
    let canonical = directory.canonicalize()?;
    let parent = canonical.parent().ok_or("fixture parent missing")?;
    let relative = canonical.file_name().ok_or("fixture leaf missing")?;
    let relative = Path::new(relative).join("before.png");
    let relative_key = NativePathKey::from_relative_path(&relative)?;
    let root_id = Uuid::new_v4();
    let location_id = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root_id,
        path: parent.to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    store.connection.execute(
        "INSERT INTO asset_locations (
          location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
          file_id_key, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search,
          modified_at_seconds, modified_at_nanoseconds
         ) SELECT ?1, asset_id, ?2, ?3, ?4, ?3, file_id_key, path_key_verified, byte_size, modified_at,
                  last_seen_at, asset_id_search, modified_at_seconds, modified_at_nanoseconds
           FROM asset_locations WHERE location_id = ?5",
        params![
            location_id,
            root_id,
            relative_key.display_lossy(),
            relative_key.as_blob(),
            entry.location_id()
        ],
    )?;
    Ok((root_id, location_id, relative_key.display_lossy()))
}

#[cfg(unix)]
#[test]
fn rename_catalog_commit_rolls_back_every_internal_boundary() -> Result<(), Box<dyn std::error::Error>> {
    let boundaries = [
        RenameCatalogCommitBoundary::EvidenceStaged,
        RenameCatalogCommitBoundary::NativeKeysReleased,
        RenameCatalogCommitBoundary::LocationsUpdated,
        RenameCatalogCommitBoundary::SearchRefreshed,
        RenameCatalogCommitBoundary::EntriesCatalogued,
        RenameCatalogCommitBoundary::OperationCompleted,
    ];
    for boundary in boundaries {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let (_, alias_id, alias_before) =
            add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
        let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
        let mut reached = false;
        let result = commit_published_rename_with_hook(
            &mut store.connection,
            true,
            operation.operation_id(),
            revision,
            106,
            &mut |current| {
                if current == boundary {
                    reached = true;
                    return Err(CatalogError::RenameTargetCatalogConflict);
                }
                Ok(())
            },
        );
        assert!(matches!(result, Err(CatalogError::RenameTargetCatalogConflict)));
        assert!(reached);
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display, path_key_verified FROM asset_locations WHERE location_id = ?1",
                [alias_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )?,
            (alias_before, true)
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [operation.entries()[0].location_id()],
                |row| row.get::<_, String>(0),
            )?,
            "before.png"
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT operations.state, operations.revision, entries.state
                 FROM rename_operations AS operations
                 JOIN rename_entries AS entries USING(operation_id)
                 WHERE operations.operation_id = ?1",
                [operation.operation_id()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                )),
            )?,
            (
                "catalog_pending".to_owned(),
                i64::try_from(revision)?,
                "published".to_owned(),
            )
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_catalog_commit_rejects_a_contradictory_alias_without_partial_updates()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    let (_, alias_id, alias_before) =
        add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
    store.connection.execute(
        "UPDATE asset_locations SET byte_size = byte_size + 1 WHERE location_id = ?1",
        [alias_id],
    )?;
    let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
    assert!(
        matches!(store.commit_published_rename(operation.operation_id(), revision, 106),
        Err(CatalogError::RenameSourceChanged { location_id }) if location_id == alias_id)
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
            [alias_id],
            |row| row.get::<_, String>(0)
        )?,
        alias_before
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
            [operation.entries()[0].location_id()],
            |row| row.get::<_, String>(0)
        )?,
        "before.png"
    );
    assert_eq!(
        store.load_unresolved_rename_operations()?[0].state,
        RenameOperationState::CatalogPending
    );
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_catalog_commit_checks_target_conflicts_in_an_alias_root() -> Result<(), Box<dyn std::error::Error>>
{
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    let (alias_root, alias_id, alias_before) =
        add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
    let after = Path::new(&alias_before).with_file_name("after.png");
    let after_key = NativePathKey::from_relative_path(&after)?;
    let conflict_id = Uuid::new_v4();
    store.connection.execute(
        "INSERT INTO asset_locations (
          location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
          file_id_key, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search
         ) SELECT ?1, asset_id, ?2, ?3, ?4, ?3, file_id_key, 1, byte_size, modified_at, last_seen_at, asset_id_search
           FROM asset_locations WHERE location_id = ?5",
        params![conflict_id, alias_root, after_key.display_lossy(), after_key.as_blob(), alias_id],
    )?;
    let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
    assert!(matches!(
        store.commit_published_rename(operation.operation_id(), revision, 106),
        Err(CatalogError::RenameTargetCatalogConflict)
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
            [alias_id],
            |row| row.get::<_, String>(0)
        )?,
        alias_before
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
            [conflict_id],
            |row| row.get::<_, String>(0)
        )?,
        after_key.display_lossy()
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
            [operation.entries()[0].location_id()],
            |row| row.get::<_, String>(0)
        )?,
        "before.png"
    );
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_fences_every_operation_phase_boundary() -> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation_id = Uuid::new_v4();
    let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
    store.prepare_rename_operation(&operation)?;

    let revision = store.transition_rename_operation(
        operation_id,
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        101,
        None,
    )?;
    assert!(matches!(
        store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Staging,
            RenameOperationState::Publishing,
            102,
            None,
        ),
        Err(CatalogError::RenameCheckpointConflict { .. })
    ));
    assert!(matches!(
        store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Published,
            102,
            Some(operation.entries()[0].source_fingerprint()),
            None,
        ),
        Err(CatalogError::RenameJournal(
            RenameJournalError::InvalidEntryTransition
        ))
    ));
    let stored = store.connection.query_row(
        "SELECT state, revision FROM rename_operations WHERE operation_id = ?1",
        [operation_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    )?;
    assert_eq!(stored, ("staging".to_owned(), 1));

    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::Staging,
        RenameEntryState::Planned,
        RenameEntryState::Staged,
        103,
        None,
        None,
    )?;
    let revision = store.transition_rename_operation(
        operation_id,
        revision,
        RenameOperationState::Staging,
        RenameOperationState::Publishing,
        104,
        None,
    )?;
    assert!(matches!(
        store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Publishing,
            RenameOperationState::CatalogPending,
            105,
            None,
        ),
        Err(CatalogError::RenameCheckpointConflict { .. })
    ));
    assert!(matches!(
        store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Catalogued,
            105,
            None,
            None,
        ),
        Err(CatalogError::RenameJournal(
            RenameJournalError::InvalidEntryTransition
        ))
    ));
    let stored = store.connection.query_row(
        "SELECT state, revision FROM rename_operations WHERE operation_id = ?1",
        [operation_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    )?;
    assert_eq!(stored, ("publishing".to_owned(), 3));

    let revision = store.checkpoint_rename_entry(
        operation_id,
        0,
        revision,
        RenameOperationState::Publishing,
        RenameEntryState::Staged,
        RenameEntryState::Published,
        106,
        Some(operation.entries()[0].source_fingerprint()),
        None,
    )?;
    assert_eq!(
        store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Publishing,
            RenameOperationState::CatalogPending,
            107,
            None,
        )?,
        5
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_rolls_back_stale_source_and_excludes_active_root()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let first = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    store.prepare_rename_operation(&first)?;
    let second = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?;
    assert!(matches!(
        store.prepare_rename_operation(&second),
        Err(CatalogError::Sqlite(_))
    ));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM rename_operations", [], |row| row
                .get::<_, i64>(0))?,
        1
    );

    store.transition_rename_operation(
        first.operation_id(),
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Cancelled,
        102,
        None,
    )?;
    assert_eq!(
        store.connection.query_row(
            "SELECT state FROM rename_entries WHERE operation_id = ?1",
            [first.operation_id()],
            |row| row.get::<_, String>(0),
        )?,
        "cancelled"
    );
    let stale = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?;
    store.connection.execute(
        "UPDATE asset_locations SET byte_size = byte_size + 1 WHERE location_id = ?1",
        [stale.entries()[0].location_id()],
    )?;
    assert!(matches!(
        store.prepare_rename_operation(&stale),
        Err(CatalogError::RenameSourceChanged { .. })
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM rename_operations WHERE operation_id = ?1",
            [stale.operation_id()],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_journal_rejects_invalid_undo_parent_lineage_before_insert() -> Result<(), Box<dyn std::error::Error>>
{
    let (directory, mut store) = rename_journal_store_fixture()?;
    let forward = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    let root_id = forward.root_id();

    let missing_parent = Uuid::new_v4();
    let missing_child =
        prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?
            .with_undo_parent(missing_parent)?;
    assert!(matches!(
        store.prepare_rename_operation(&missing_child),
        Err(CatalogError::RenameUndoParentInvalid)
    ));

    let cross_root_parent = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        cross_root_parent,
        Uuid::new_v4(),
        RenameOperationState::Completed,
        RenameOperationLineage::Forward,
    )?;
    let cross_root_child =
        prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 102)?
            .with_undo_parent(cross_root_parent)?;
    assert!(matches!(
        store.prepare_rename_operation(&cross_root_child),
        Err(CatalogError::RenameUndoParentInvalid)
    ));

    let cancelled_parent = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        cancelled_parent,
        root_id,
        RenameOperationState::Cancelled,
        RenameOperationLineage::Forward,
    )?;
    let cancelled_parent_child =
        prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?
            .with_undo_parent(cancelled_parent)?;
    assert!(matches!(
        store.prepare_rename_operation(&cancelled_parent_child),
        Err(CatalogError::RenameUndoParentInvalid)
    ));

    let legacy_parent = Uuid::new_v4();
    assert!(
        insert_rename_operation_with_lineage(
            &store.connection,
            legacy_parent,
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Legacy,
        )
        .is_err(),
        "Legacy lineage must remain migration-only"
    );

    let grandparent = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        grandparent,
        root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Forward,
    )?;
    let undo_parent = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        undo_parent,
        root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Undo {
            parent_operation_id: grandparent,
        },
    )?;
    let undo_parent_child =
        prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 105)?
            .with_undo_parent(undo_parent)?;
    assert!(matches!(
        store.prepare_rename_operation(&undo_parent_child),
        Err(CatalogError::RenameUndoParentInvalid)
    ));

    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM rename_operations
             WHERE operation_id IN (?1, ?2, ?3, ?4)",
            params![
                missing_child.operation_id(),
                cross_root_child.operation_id(),
                cancelled_parent_child.operation_id(),
                undo_parent_child.operation_id(),
            ],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_journal_allows_replacement_of_cancelled_undo_and_blocks_other_duplicates()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let seed = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    let root_id = seed.root_id();
    let parent_operation_id = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        parent_operation_id,
        root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Forward,
    )?;
    insert_rename_operation_with_lineage(
        &store.connection,
        Uuid::new_v4(),
        root_id,
        RenameOperationState::Cancelled,
        RenameOperationLineage::Undo { parent_operation_id },
    )?;

    let undo = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?
        .with_undo_parent(parent_operation_id)?;
    store.prepare_rename_operation(&undo)?;
    let loaded = store.load_unresolved_rename_operations()?;
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].lineage,
        RenameOperationLineage::Undo { parent_operation_id }
    );
    assert!(
        store
            .connection
            .execute(
                "DELETE FROM rename_operations WHERE operation_id = ?1",
                [parent_operation_id],
            )
            .is_err(),
        "Undo lineage parent deletion must be restricted"
    );

    let duplicate = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 102)?
        .with_undo_parent(parent_operation_id)?;
    assert!(matches!(
        store.prepare_rename_operation(&duplicate),
        Err(CatalogError::RenameUndoAlreadyExists)
    ));

    let second_parent = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        second_parent,
        root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Forward,
    )?;
    insert_rename_operation_with_lineage(
        &store.connection,
        Uuid::new_v4(),
        root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Undo {
            parent_operation_id: second_parent,
        },
    )?;
    let terminal_duplicate =
        prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?
            .with_undo_parent(second_parent)?;
    assert!(matches!(
        store.prepare_rename_operation(&terminal_duplicate),
        Err(CatalogError::RenameUndoAlreadyExists)
    ));
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_rejects_illegal_transitions_and_corrupt_native_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    store.prepare_rename_operation(&operation)?;
    assert!(matches!(
        store.transition_rename_operation(
            operation.operation_id(),
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Completed,
            101,
            None,
        ),
        Err(CatalogError::RenameJournal(
            RenameJournalError::InvalidOperationTransition
        ))
    ));
    store.connection.execute(
        "UPDATE rename_entries SET staging_path_key = X'01' WHERE operation_id = ?1",
        [operation.operation_id()],
    )?;
    assert!(store.load_unresolved_rename_operations().is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn rename_runtime_journal_rejects_a_persisted_phase_entry_mismatch() -> Result<(), Box<dyn std::error::Error>>
{
    let (directory, mut store) = rename_journal_store_fixture()?;
    let operation = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
    store.prepare_rename_operation(&operation)?;
    store.transition_rename_operation(
        operation.operation_id(),
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        101,
        None,
    )?;

    // The schema transition graph deliberately mirrors the coarse Rust graph. Strict runtime
    // rehydration must still reject a journal that bypassed the phase-boundary API.
    store.connection.execute(
        "UPDATE rename_operations SET state = 'publishing', revision = 2, updated_at_ms = 102
         WHERE operation_id = ?1",
        [operation.operation_id()],
    )?;
    assert!(matches!(
        store.load_unresolved_rename_operations(),
        Err(CatalogError::MalformedRenameJournal)
    ));
    Ok(())
}

#[test]
fn rename_runtime_journal_finalizes_an_already_restored_operation() -> Result<(), Box<dyn std::error::Error>>
{
    let mut store = CatalogStore::open_in_memory(false)?;
    let operation_id = Uuid::new_v4();
    insert_rename_operation(
        &store.connection,
        operation_id,
        Uuid::new_v4(),
        RenameOperationState::RollingBack,
    )?;
    insert_rename_entry(&store.connection, operation_id, RenameEntryState::RolledBack)?;
    assert_eq!(
        store.transition_rename_operation(
            operation_id,
            0,
            RenameOperationState::RollingBack,
            RenameOperationState::RolledBack,
            11,
            Some("recovered"),
        )?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT state FROM rename_operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get::<_, String>(0),
        )?,
        "rolled_back"
    );
    Ok(())
}

fn prepare_v6_native_path_fixture(
    database_path: &Path,
    root_path: &Path,
) -> Result<(Uuid, Uuid), CatalogError> {
    let root_id = Uuid::from_u128(0x100);
    let asset_id = Uuid::from_u128(0x200);
    let mut connection = Connection::open(database_path)?;
    configure_connection(&connection, false)?;
    connection.execute_batch(
        "CREATE TABLE schema_migrations (
           version INTEGER PRIMARY KEY NOT NULL,
           applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
         ) STRICT;",
    )?;
    for (version, sql) in [
        (
            CORE_MIGRATION_VERSION,
            include_str!("../migrations/0001_core.sql"),
        ),
        (
            FTS5_MIGRATION_VERSION,
            include_str!("../migrations/0002_fts5.sql"),
        ),
        (
            BROWSE_MIGRATION_VERSION,
            include_str!("../migrations/0003_browse.sql"),
        ),
        (4, include_str!("../migrations/0004_search_join.sql")),
        (5, include_str!("../migrations/0005_search_layout.sql")),
        (
            SCAN_LEASE_MIGRATION_VERSION,
            include_str!("../migrations/0006_scan_leases.sql"),
        ),
    ] {
        apply_migration(&mut connection, version, sql)?;
    }
    connection.execute(
        "INSERT INTO roots (id, path, created_at) VALUES (?1, ?2, 1)",
        params![root_id, root_path.to_string_lossy()],
    )?;
    connection.execute(
        "INSERT INTO assets (id, media_type, width, height, created_at, updated_at)
         VALUES (?1, 'image/png', 16, 16, 1, 1)",
        [asset_id],
    )?;
    for relative_path in ["observed.png", "missing.png", "lossy�.png"] {
        connection.execute(
            "INSERT INTO asset_locations (
               asset_id, root_id, relative_path, byte_size, modified_at, last_seen_at, asset_id_search
             ) VALUES (?1, ?2, ?3, 32, 1, 1, ?4)",
            params![asset_id, root_id, relative_path, asset_id.to_string()],
        )?;
    }
    connection.execute(
        "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
         VALUES (?1, 'observed.png', 'observed.png', 'fixture', 'image/png')",
        [asset_id.to_string()],
    )?;
    connection.execute(
        "INSERT INTO asset_metadata (asset_id, namespace, key, value_json)
         VALUES (?1, 'fixture', 'camera', '\"test\"')",
        [asset_id],
    )?;
    connection.execute(
        "INSERT INTO geometry_edits (asset_id, revision, updated_at) VALUES (?1, 0, 1)",
        [asset_id],
    )?;
    connection.execute(
        "INSERT INTO cache_entries (
           cache_key, asset_id, representation, lod, geometry_revision, color_space,
           relative_path, byte_size, last_accessed_at, created_at
         ) VALUES ('fixture-preview', ?1, 'preview', 160, 0, 'srgb', 'fixture.rgba', 64, 1, 1)",
        [asset_id],
    )?;
    connection.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
         ) VALUES (?1, 1, 2, 3, 0)",
        [root_id],
    )?;
    connection.execute(
        "INSERT INTO active_root_scans (
           root_id, scan_id, started_at, lease_expires_at, processed_count, total_count,
           discovered_count, issue_count
         ) VALUES (?1, ?2, 1, 9999999999999, 0, 3, 0, 0)",
        params![root_id, Uuid::from_u128(0x300)],
    )?;
    Ok((root_id, asset_id))
}

fn foreign_key_check_is_clean(connection: &Connection) -> Result<bool, CatalogError> {
    Ok(connection
        .query_row("PRAGMA foreign_key_check", [], |row| row.get::<_, String>(0))
        .optional()?
        .is_none())
}

pub fn reconcile_directory_snapshot(
    store: &mut CatalogStore,
    root: &Path,
    clock_ms: i64,
) -> Result<atlas_library_scanner::ScanCompletion, Box<dyn std::error::Error>> {
    use atlas_library_scanner::ScanOptions;

    reconcile_directory_snapshot_with_options(store, root, clock_ms, ScanOptions::default())
}

fn reconcile_directory_snapshot_with_options(
    store: &mut CatalogStore,
    root: &Path,
    clock_ms: i64,
    options: atlas_library_scanner::ScanOptions,
) -> Result<atlas_library_scanner::ScanCompletion, Box<dyn std::error::Error>> {
    use atlas_library_scanner::ScanSession;

    let mut session = ScanSession::start(root, options)?;
    store.begin_scan_at_with_depth(
        &session.progress(),
        clock_ms,
        clock_ms.saturating_add(100),
        atlas_library_scanner::ScanDepth::from_recursive(options.recursive),
    )?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, clock_ms.saturating_add(1), clock_ms.saturating_add(101))?;
    }
    let completion = session.finish()?;
    store.complete_scan_at(&completion, clock_ms.saturating_add(2))?;
    Ok(completion)
}

fn prepare_v7_snapshot_fixture(
    database_path: &Path,
    root_path: &Path,
) -> Result<(Uuid, Uuid, Uuid), CatalogError> {
    let (root_id, asset_id) = prepare_v6_native_path_fixture(database_path, root_path)?;
    let mut connection = Connection::open(database_path)?;
    configure_connection(&connection, false)?;
    apply_native_path_migration(&mut connection, &mut |_| Ok(()))?;
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        7
    );
    let scan_id = connection.query_row(
        "SELECT scan_id FROM active_root_scans WHERE root_id = ?1",
        [root_id],
        |row| row.get::<_, Uuid>(0),
    )?;
    Ok((root_id, asset_id, scan_id))
}

fn assert_native_path_fixture_counts(connection: &Connection) -> Result<(), CatalogError> {
    for (table, expected) in [
        ("roots", 1),
        ("assets", 1),
        ("asset_locations", 3),
        ("asset_metadata", 1),
        ("geometry_edits", 1),
        ("cache_entries", 1),
        ("asset_search", 1),
        ("root_scan_state", 1),
        ("active_root_scans", 1),
    ] {
        let count = connection.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })?;
        assert_eq!(count, expected, "unexpected fixture row count for {table}");
    }
    Ok(())
}

fn add_searchable_asset(
    store: &mut CatalogStore,
    root_id: Uuid,
    asset_id: Uuid,
    relative_path: &str,
    tags: &str,
) -> Result<(), CatalogError> {
    let mut asset = test_asset(asset_id);
    asset.content_hash = None;
    store.upsert_asset(&asset)?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id,
        root_id,
        relative_path: PathBuf::from(relative_path),
        file_id: None,
        byte_size: 1_024,
        modified_at: 2,
        last_seen_at: 3,
    })?;
    store.replace_search_document(&SearchDocument {
        asset_id,
        file_name: Path::new(relative_path)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        path: relative_path.to_owned(),
        tags: tags.to_owned(),
        metadata: "image/jpeg 6000x4000".to_owned(),
    })?;
    Ok(())
}

fn synthetic_scan_report(asset_count: usize, scan_number: u128) -> Result<ScanReport, CatalogError> {
    let root_id = Uuid::from_u128(1);
    let root_path = test_absolute_root("benchmark");
    let root_path_key = NativePathKey::from_absolute_path(&root_path)?;
    let assets = (0..asset_count)
        .map(|index| {
            let relative_path = format!("batch/image-{index:06}.jpg");
            let file_name = format!("image-{index:06}.jpg");
            let relative_path_key = NativePathKey::from_relative_path(Path::new(&relative_path))?;
            let absolute_path = root_path.join(&relative_path);
            let absolute_path_display = absolute_path.display().to_string();
            Ok(ScannedAsset {
                asset_id: Uuid::from_u128(index as u128 + 10),
                root_id,
                absolute_path_key: NativePathKey::from_absolute_path(&absolute_path)?,
                absolute_path_display: absolute_path_display.clone(),
                relative_path_key,
                relative_path_display: relative_path.clone(),
                absolute_path: absolute_path_display,
                relative_path,
                file_name,
                media_type: "image/jpeg".to_owned(),
                width: 6_000,
                height: 4_000,
                captured_at_ms: None,
                byte_size: 2_000_000,
                modified_at_ms: 1,
                modified_at_seconds: 0,
                modified_at_nanoseconds: 1_234_567,
                file_id_key: None,
                file_id: Some(format!("fixture-{index}")),
            })
        })
        .collect::<Result<Vec<_>, CatalogError>>()?;
    let observed_path_keys = assets
        .iter()
        .map(|asset| ObservedPath {
            relative_path_key: asset.relative_path_key.clone(),
            relative_path_display: asset.relative_path_display.clone(),
            file_id_key: asset.file_id_key.clone(),
            byte_size: asset.byte_size,
            modified_at_ms: asset.modified_at_ms,
            modified_at_seconds: asset.modified_at_seconds,
            modified_at_nanoseconds: asset.modified_at_nanoseconds,
        })
        .collect();
    Ok(ScanReport {
        scan_id: Uuid::from_u128(scan_number),
        root_id,
        root_path_key,
        root_file_id_key: None,
        root_path_display: root_path.display().to_string(),
        root_path: root_path.display().to_string(),
        started_at_ms: i64::try_from(scan_number).unwrap_or(i64::MAX - 1),
        completed_at_ms: i64::try_from(scan_number).unwrap_or(i64::MAX),
        discovered_count: assets.len(),
        skipped_count: 0,
        reconciliation_safe: true,
        observed_paths: assets.iter().map(|asset| asset.relative_path.clone()).collect(),
        observed_path_keys,
        assets,
        issues: Vec::new(),
    })
}

#[test]
fn recent_library_roots_report_verified_browse_totals() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let report = synthetic_scan_report(3, 100)?;
    store.apply_scan_report(&report)?;

    assert_eq!(
        store.recent_library_roots(1)?,
        vec![super::LibraryRootSummary {
            id: report.root_id,
            path: test_absolute_root("benchmark"),
            total: 3,
        }]
    );
    Ok(())
}

fn warm_scan_vm_steps(asset_count: usize) -> Result<u64, CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&synthetic_scan_report(asset_count, 100)?)?;
    let callbacks = Arc::new(AtomicU64::new(0));
    let observed_callbacks = Arc::clone(&callbacks);
    store.connection.progress_handler(
        100,
        Some(move || {
            observed_callbacks.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    store.apply_scan_report(&synthetic_scan_report(asset_count, 200)?)?;
    store.connection.progress_handler(0, None::<fn() -> bool>)?;
    Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
}

#[test]
fn warm_scan_search_refresh_has_linear_vm_work() -> Result<(), CatalogError> {
    let small = warm_scan_vm_steps(128)?;
    let large = warm_scan_vm_steps(256)?;
    assert!(
        large <= small.saturating_mul(3),
        "doubling a warm scan must remain linear: 128 assets used {small} VM steps, 256 used {large}"
    );
    Ok(())
}

#[test]
fn bulk_scan_search_refresh_replaces_documents_without_duplicates() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&synthetic_scan_report(32, 100)?)?;
    store.apply_scan_report(&synthetic_scan_report(32, 200)?)?;
    let search_document_count =
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                row.get::<_, i64>(0)
            })?;
    assert_eq!(search_document_count, 32);
    assert_eq!(store.search_asset_ids("image", 64)?.len(), 32);
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [Uuid::from_u128(1)],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        None,
        "legacy whole-report scans must not publish an exact fingerprint generation"
    );
    Ok(())
}

#[test]
fn initializes_full_schema_and_searches_assets() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let root_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();

    store.upsert_root(&RootRecord {
        id: root_id,
        path: test_absolute_root("library"),
        volume_id: Some("volume-1".to_owned()),
        created_at: 1,
    })?;
    store.upsert_asset(&test_asset(asset_id))?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id,
        root_id,
        relative_path: PathBuf::from("Bretagne/cote-sauvage.jpg"),
        file_id: Some("file-42".to_owned()),
        byte_size: 12_000_000,
        modified_at: 2,
        last_seen_at: 3,
    })?;
    store.replace_search_document(&SearchDocument {
        asset_id,
        file_name: "cote-sauvage.jpg".to_owned(),
        path: "Bretagne/cote-sauvage.jpg".to_owned(),
        tags: "Bretagne mer littoral".to_owned(),
        metadata: "Nikon 50mm".to_owned(),
    })?;

    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(store.asset_count()?, 1);
    assert!(store.asset_exists(asset_id)?);
    assert_eq!(store.search_asset_ids("Bretagne", 10)?, vec![asset_id]);
    store.quick_check()?;
    Ok(())
}

#[test]
fn canvas_positions_are_atomic_root_scoped_upserted_and_returned_by_browse() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let root_id = Uuid::new_v4();
    let other_root_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();
    let second_asset_id = Uuid::new_v4();
    for (id, name) in [(root_id, "canvas-primary"), (other_root_id, "canvas-other")] {
        store.upsert_root(&RootRecord {
            id,
            path: test_absolute_root(name),
            volume_id: None,
            created_at: 1,
        })?;
    }
    store.upsert_asset(&test_asset(asset_id))?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id,
        root_id,
        relative_path: PathBuf::from("placed.jpg"),
        file_id: None,
        byte_size: 10,
        modified_at: 2,
        last_seen_at: 3,
    })?;
    let mut second_asset = test_asset(second_asset_id);
    second_asset.content_hash = Some("blake3:second-canvas-asset".to_owned());
    store.upsert_asset(&second_asset)?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: second_asset_id,
        root_id,
        relative_path: PathBuf::from("placed-second.jpg"),
        file_id: None,
        byte_size: 20,
        modified_at: 2,
        last_seen_at: 3,
    })?;
    let location_key = browse_location_key(&store, root_id, asset_id)?;
    let second_location_key = browse_location_key(&store, root_id, second_asset_id)?;
    let initial = CanvasRect::new(-120.5, 87.25, 320.0, 180.0)?;

    assert_eq!(
        store.set_canvas_position(root_id, location_key, initial, 10)?,
        initial
    );
    assert_eq!(
        store
            .list_browse_assets(root_id, 0, 10)?
            .assets
            .into_iter()
            .find(|asset| asset.location_key == location_key)
            .and_then(|asset| asset.canvas_rect),
        Some(initial)
    );
    let moved = CanvasRect::new(640.0, -48.0, 320.0, 180.0)?;
    assert_eq!(
        store.set_canvas_position(root_id, location_key, moved, 20)?,
        moved
    );
    assert_eq!(
        store.list_browse_locations(root_id, &[location_key])?.assets[0]
            .asset
            .canvas_rect,
        Some(moved)
    );
    let second_moved = CanvasRect::new(-320.0, 240.0, 160.0, 90.0)?;
    assert_eq!(
        store.set_canvas_positions(
            root_id,
            &[(location_key, moved), (second_location_key, second_moved)],
            25,
        )?,
        vec![(location_key, moved), (second_location_key, second_moved)]
    );
    let grouped = store.list_browse_locations(root_id, &[location_key, second_location_key])?;
    assert_eq!(
        grouped
            .assets
            .iter()
            .find(|entry| entry.asset.location_key == location_key)
            .and_then(|entry| entry.asset.canvas_rect),
        Some(moved)
    );
    assert_eq!(
        grouped
            .assets
            .iter()
            .find(|entry| entry.asset.location_key == second_location_key)
            .and_then(|entry| entry.asset.canvas_rect),
        Some(second_moved)
    );
    assert!(matches!(
        store.set_canvas_position(other_root_id, location_key, moved, 30),
        Err(CatalogError::AssetLocationNotFound)
    ));
    let uncommitted = CanvasRect::new(999.0, 999.0, 320.0, 180.0)?;
    assert!(matches!(
        store.set_canvas_positions(
            other_root_id,
            &[(location_key, uncommitted), (second_location_key, uncommitted)],
            31,
        ),
        Err(CatalogError::AssetLocationNotFound)
    ));
    assert_eq!(
        store.list_browse_locations(root_id, &[location_key])?.assets[0]
            .asset
            .canvas_rect,
        Some(moved),
        "a rejected group must not partially update any rectangle"
    );
    assert!(matches!(
        store.set_canvas_positions(root_id, &[], 32),
        Err(CatalogError::InvalidCanvasPositionBatch)
    ));
    assert!(matches!(
        store.set_canvas_positions(
            root_id,
            &[(location_key, moved), (location_key, uncommitted)],
            33,
        ),
        Err(CatalogError::DuplicateCanvasPosition(duplicate)) if duplicate == location_key
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM boards WHERE root_id = ?1",
            [root_id],
            |row| { row.get::<_, i64>(0) }
        )?,
        1
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM board_nodes", [], |row| row.get::<_, i64>(0))?,
        2
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    Ok(())
}

#[test]
fn canvas_rect_rejects_non_finite_zero_and_unbounded_values() {
    for rect in [
        [f64::NAN, 0.0, 10.0, 10.0],
        [0.0, 0.0, 0.0, 10.0],
        [0.0, 0.0, 10.0, f64::INFINITY],
        [1_000_000_001.0, 0.0, 10.0, 10.0],
    ] {
        assert!(matches!(
            CanvasRect::new(rect[0], rect[1], rect[2], rect[3]),
            Err(CatalogError::InvalidCanvasRect)
        ));
    }
}

#[test]
fn unicode_note_persists_after_reopen_and_is_indexed_atomically() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let database_path = directory.path().join("catalog.sqlite3");
    let config = CatalogStoreConfig::local_default(database_path);
    let asset_id = Uuid::new_v4();
    let note = "Café d’été 日本語 🌅 — éclairage rasante";
    {
        let mut store = CatalogStore::open(&config)?;
        store.upsert_asset(&test_asset(asset_id))?;
        store.set_asset_note(asset_id, note)?;
        assert_eq!(store.asset_note(asset_id)?.as_deref(), Some(note));
        assert_eq!(store.search_asset_ids("Café", 10)?, [asset_id]);
        assert_eq!(store.search_asset_ids("日本語", 10)?, [asset_id]);
        store.quick_check()?;
    }

    let reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.asset_note(asset_id)?.as_deref(), Some(note));
    assert_eq!(reopened.search_asset_ids("été", 10)?, [asset_id]);
    Ok(())
}

#[test]
fn asset_note_bounds_and_missing_assets_fail_closed() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let missing = Uuid::new_v4();
    assert!(matches!(
        store.set_asset_note(missing, "hello"),
        Err(CatalogError::AssetNotFound(id)) if id == missing
    ));
    let asset_id = Uuid::new_v4();
    store.upsert_asset(&test_asset(asset_id))?;
    let too_long = "é".repeat(MAX_ASSET_NOTE_CHARS.saturating_add(1));
    assert!(matches!(
        store.set_asset_note(asset_id, &too_long),
        Err(CatalogError::AssetNoteTooLong)
    ));
    assert_eq!(store.asset_note(asset_id)?, None);
    Ok(())
}

#[test]
fn browse_search_is_root_scoped_paged_and_preserves_layout_indices() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let primary_root = Uuid::new_v4();
    let other_root = Uuid::new_v4();
    for (id, root_name) in [(primary_root, "primary"), (other_root, "other")] {
        store.upsert_root(&RootRecord {
            id,
            path: test_absolute_root(root_name),
            volume_id: None,
            created_at: 1,
        })?;
    }

    let first_match = Uuid::new_v4();
    let non_match = Uuid::new_v4();
    let second_match = Uuid::new_v4();
    add_searchable_asset(
        &mut store,
        primary_root,
        first_match,
        "00-cote-sauvage.jpg",
        "Bretagne mer",
    )?;
    add_searchable_asset(
        &mut store,
        primary_root,
        non_match,
        "10-montagne.jpg",
        "Alpes neige",
    )?;
    add_searchable_asset(
        &mut store,
        primary_root,
        second_match,
        "20-phare.jpg",
        "Bretagne littoral",
    )?;
    add_searchable_asset(
        &mut store,
        other_root,
        Uuid::new_v4(),
        "hors-racine.jpg",
        "Bretagne",
    )?;

    let complete_page = store.search_browse_assets(primary_root, "bretagne!!!", 0, 20)?;
    let mut layout_indices = complete_page
        .assets
        .iter()
        .map(|result| result.layout_index)
        .collect::<Vec<_>>();
    layout_indices.sort_unstable();
    assert_eq!(layout_indices, vec![0, 2]);
    assert_eq!(complete_page.context_total, 3);
    assert!(
        complete_page
            .assets
            .iter()
            .all(|result| result.layout_index < complete_page.context_total)
    );
    assert!(
        complete_page
            .assets
            .iter()
            .all(|result| result.asset.root_id == primary_root)
    );

    let first_page = store.search_browse_assets(primary_root, "bretagne!!!", 0, 1)?;
    assert_eq!(first_page.query, "bretagne!!!");
    assert_eq!(first_page.total, 2);
    assert_eq!(first_page.assets.len(), 1);
    assert_eq!(first_page.assets[0], complete_page.assets[0]);

    let second_page = store.search_browse_assets(primary_root, "Bretagne", 1, 1)?;
    assert_eq!(second_page.total, 2);
    assert_eq!(second_page.assets.len(), 1);
    assert_eq!(second_page.assets[0], complete_page.assets[1]);
    let matched_ids = complete_page
        .assets
        .iter()
        .map(|result| result.asset.asset_id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        matched_ids,
        std::collections::HashSet::from([first_match, second_match])
    );

    let beyond_last_page = store.search_browse_assets(primary_root, "Bretagne", 20, 10)?;
    assert_eq!(beyond_last_page.total, 2);
    assert!(beyond_last_page.assets.is_empty());

    let empty = store.search_browse_assets(primary_root, "---", 0, 20)?;
    assert_eq!(empty.total, 0);
    assert_eq!(empty.context_total, 3);
    assert!(empty.assets.is_empty());
    Ok(())
}

fn scoped_search_fixture() -> Result<(CatalogStore, Uuid, [Uuid; 3]), CatalogError> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let root_id = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root_id,
        path: test_absolute_root("scoped"),
        volume_id: None,
        created_at: 1,
    })?;
    let first = Uuid::new_v4();
    let favorite = Uuid::new_v4();
    let other_favorite = Uuid::new_v4();
    add_searchable_asset(&mut store, root_id, first, "00-a.jpg", "bretagne")?;
    add_searchable_asset(&mut store, root_id, favorite, "10-b.jpg", "bretagne")?;
    add_searchable_asset(&mut store, root_id, other_favorite, "trip/20-c.jpg", "alpes")?;
    store.update_asset_classification(first, 0, false, None, 9)?;
    store.update_asset_classification(favorite, 4, true, Some("red"), 10)?;
    store.update_asset_classification(other_favorite, 0, true, None, 11)?;
    Ok((store, root_id, [first, favorite, other_favorite]))
}

#[test]
fn scoped_search_uses_the_navigable_order_without_a_root_wide_index() -> Result<(), CatalogError> {
    let (mut store, root_id, [_, favorite, other_favorite]) = scoped_search_fixture()?;

    let favorites = BrowseClassificationFilter {
        minimum_rating: None,
        favorite_only: true,
        label: None,
    };
    let favorite_page = store.search_scoped_browse_assets(
        root_id,
        "bretagne",
        0,
        40,
        SearchBrowseScope {
            collection_id: None,
            filter: &favorites,
            sort: BrowseSort::default(),
            folder_prefix: None,
        },
    )?;
    let favorite_browse =
        store.list_sorted_browse_assets(root_id, &favorites, BrowseSort::default(), None, 0, 20)?;
    assert_eq!(favorite_page.total, 1);
    assert_eq!(favorite_page.context_total, favorite_browse.total);
    assert_eq!(favorite_page.context_total, 2);
    assert_eq!(favorite_page.assets.len(), 1);
    assert_eq!(favorite_page.assets[0].asset.asset_id, favorite);
    assert_eq!(favorite_page.assets[0].layout_index, 0);
    assert!(favorite_page.assets[0].layout_index < favorite_page.context_total);
    store.set_asset_note(favorite, "carnet de voyage")?;
    let noted_page = store.search_scoped_browse_assets(
        root_id,
        "carnet",
        0,
        40,
        SearchBrowseScope {
            collection_id: None,
            filter: &favorites,
            sort: BrowseSort::default(),
            folder_prefix: None,
        },
    )?;
    assert_eq!(noted_page.total, 1);
    assert_eq!(noted_page.context_total, favorite_page.context_total);
    assert_eq!(noted_page.assets[0].asset.asset_id, favorite);
    assert_eq!(
        noted_page.assets[0].layout_index,
        favorite_page.assets[0].layout_index
    );

    let rated = BrowseClassificationFilter {
        minimum_rating: Some(4),
        favorite_only: false,
        label: None,
    };
    let rated_page = store.search_scoped_browse_assets(
        root_id,
        "bretagne",
        0,
        40,
        SearchBrowseScope {
            collection_id: None,
            filter: &rated,
            sort: BrowseSort::default(),
            folder_prefix: None,
        },
    )?;
    assert_eq!(rated_page.total, 1);
    assert_eq!(rated_page.context_total, 1);
    assert_eq!(rated_page.assets[0].layout_index, 0);

    let folder_page = store.search_scoped_browse_assets(
        root_id,
        "alpes",
        0,
        40,
        SearchBrowseScope {
            collection_id: None,
            filter: &BrowseClassificationFilter::default(),
            sort: BrowseSort::default(),
            folder_prefix: Some("trip"),
        },
    )?;
    assert_eq!(folder_page.total, 1);
    assert_eq!(folder_page.context_total, 1);
    assert_eq!(folder_page.assets[0].layout_index, 0);
    assert_eq!(folder_page.assets[0].asset.asset_id, other_favorite);
    Ok(())
}

#[test]
fn scoped_search_preserves_descending_and_manual_collection_order() -> Result<(), CatalogError> {
    let (mut store, root_id, [first, _, other_favorite]) = scoped_search_fixture()?;

    let descending = BrowseSort {
        field: BrowseSortField::Name,
        direction: BrowseSortDirection::Desc,
    };
    let descending_page = store.search_scoped_browse_assets(
        root_id,
        "bretagne",
        0,
        1,
        SearchBrowseScope {
            collection_id: None,
            filter: &BrowseClassificationFilter::default(),
            sort: descending,
            folder_prefix: None,
        },
    )?;
    let descending_browse = store.list_sorted_browse_assets(
        root_id,
        &BrowseClassificationFilter::default(),
        descending,
        None,
        0,
        20,
    )?;
    assert_eq!(descending_page.context_total, descending_browse.total);
    assert_eq!(descending_page.total, 2);
    assert_eq!(descending_page.assets.len(), 1);
    let first_hit = &descending_page.assets[0];
    let expected_index = descending_browse
        .assets
        .iter()
        .position(|asset| asset.asset_id == first_hit.asset.asset_id)
        .ok_or(CatalogError::AssetNotFound(first_hit.asset.asset_id))?;
    assert_eq!(first_hit.layout_index, expected_index);
    let second_page = store.search_scoped_browse_assets(
        root_id,
        "bretagne",
        1,
        1,
        SearchBrowseScope {
            collection_id: None,
            filter: &BrowseClassificationFilter::default(),
            sort: descending,
            folder_prefix: None,
        },
    )?;
    assert_eq!(second_page.assets.len(), 1);
    assert_ne!(second_page.assets[0].layout_index, first_hit.layout_index);

    let browse = store.list_browse_assets(root_id, 0, 20)?;
    let collection = store.create_manual_collection("Sélection", 20)?;
    let later = browse
        .assets
        .iter()
        .find(|asset| asset.asset_id == other_favorite)
        .ok_or(CatalogError::AssetNotFound(other_favorite))?;
    let earlier = browse
        .assets
        .iter()
        .find(|asset| asset.asset_id == first)
        .ok_or(CatalogError::AssetNotFound(first))?;
    store.add_locations_to_manual_collection(root_id, collection.id, &[later.location_key], 21)?;
    store.add_locations_to_manual_collection(root_id, collection.id, &[earlier.location_key], 22)?;
    let collection_page = store.search_scoped_browse_assets(
        root_id,
        "bretagne",
        0,
        40,
        SearchBrowseScope {
            collection_id: Some(collection.id),
            filter: &BrowseClassificationFilter::default(),
            sort: BrowseSort::default(),
            folder_prefix: None,
        },
    )?;
    let collection_browse = store.list_sorted_manual_collection_assets(
        root_id,
        collection.id,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        None,
        0,
        20,
    )?;
    assert_eq!(collection_page.total, 1);
    assert_eq!(collection_page.context_total, collection_browse.total);
    assert_eq!(collection_page.context_total, 2);
    assert_eq!(collection_page.assets[0].asset.asset_id, first);
    let collection_index = collection_browse
        .assets
        .iter()
        .position(|asset| asset.asset_id == first)
        .ok_or(CatalogError::AssetNotFound(first))?;
    assert_eq!(collection_page.assets[0].layout_index, collection_index);
    assert_eq!(collection_index, 1);
    Ok(())
}

#[test]
fn browse_locations_refresh_is_bounded_root_scoped_and_preserves_layout_indices() -> Result<(), CatalogError>
{
    let mut store = CatalogStore::open_in_memory(true)?;
    let primary_root = Uuid::new_v4();
    let other_root = Uuid::new_v4();
    for (id, root_name) in [(primary_root, "primary"), (other_root, "other")] {
        store.upsert_root(&RootRecord {
            id,
            path: test_absolute_root(root_name),
            volume_id: None,
            created_at: 1,
        })?;
    }
    for (asset_id, relative_path) in [
        (Uuid::new_v4(), "00-first.jpg"),
        (Uuid::new_v4(), "10-middle.jpg"),
        (Uuid::new_v4(), "20-last.jpg"),
    ] {
        add_searchable_asset(&mut store, primary_root, asset_id, relative_path, "primary")?;
    }
    add_searchable_asset(&mut store, other_root, Uuid::new_v4(), "00-other.jpg", "other")?;

    let primary = store.list_browse_assets(primary_root, 0, 10)?;
    let other = store.list_browse_assets(other_root, 0, 10)?;
    let requested = [
        primary.assets[2].location_key,
        primary.assets[0].location_key,
        primary.assets[2].location_key,
        other.assets[0].location_key,
    ];
    let refreshed = store.list_browse_locations(primary_root, &requested)?;
    assert_eq!(refreshed.root_id, primary_root);
    assert_eq!(refreshed.total, 3);
    assert_eq!(
        refreshed
            .assets
            .iter()
            .map(|result| (result.layout_index, result.asset.location_key))
            .collect::<Vec<_>>(),
        vec![
            (0, primary.assets[0].location_key),
            (2, primary.assets[2].location_key)
        ]
    );
    let too_many = vec![Uuid::nil(); 10_001];
    assert!(matches!(
        store.list_browse_locations(primary_root, &too_many),
        Err(CatalogError::BrowseLocationLimitExceeded)
    ));
    Ok(())
}

#[test]
fn migrates_version_three_locations_for_indexed_search_join() -> Result<(), CatalogError> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let root_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();
    {
        let mut connection = Connection::open(&database_path)?;
        configure_connection(&connection, false)?;
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
               version INTEGER PRIMARY KEY NOT NULL,
               applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
             ) STRICT;",
        )?;
        apply_migration(
            &mut connection,
            CORE_MIGRATION_VERSION,
            include_str!("../migrations/0001_core.sql"),
        )?;
        apply_migration(
            &mut connection,
            FTS5_MIGRATION_VERSION,
            include_str!("../migrations/0002_fts5.sql"),
        )?;
        apply_migration(
            &mut connection,
            BROWSE_MIGRATION_VERSION,
            include_str!("../migrations/0003_browse.sql"),
        )?;
        connection.execute(
            "INSERT INTO roots (id, path, created_at) VALUES (?1, '/legacy', 1)",
            [root_id],
        )?;
        connection.execute(
            "INSERT INTO assets (
               id, media_type, width, height, created_at, updated_at
             ) VALUES (?1, 'image/jpeg', 6000, 4000, 1, 1)",
            [asset_id],
        )?;
        connection.execute(
            "INSERT INTO asset_locations (
               asset_id, root_id, relative_path, byte_size, modified_at, last_seen_at
             ) VALUES (?1, ?2, 'legacy.jpg', 1024, 1, 1)",
            params![asset_id, root_id],
        )?;
        connection.execute(
            "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
             VALUES (?1, 'legacy.jpg', 'legacy.jpg', 'archive', 'image/jpeg')",
            [asset_id.to_string()],
        )?;
    }

    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    let (verified, search_key): (i64, String) = store.connection.query_row(
        "SELECT path_key_verified, asset_id_search FROM asset_locations WHERE asset_id = ?1",
        [asset_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(verified, 0, "a missing legacy file stays unverified");
    assert_eq!(search_key, asset_id.to_string());
    let absent = store.search_browse_assets(root_id, "archive", 0, 20)?;
    assert_eq!(absent.total, 0);
    assert_eq!(absent.context_total, 0);
    let key = NativePathKey::from_relative_path(Path::new("legacy.jpg"))?;
    store.connection.execute(
        "UPDATE asset_locations
         SET relative_path_key = ?1, path_key_verified = 1
         WHERE asset_id = ?2",
        params![key.as_blob(), asset_id],
    )?;
    let page = store.search_browse_assets(root_id, "archive", 0, 20)?;
    assert_eq!(page.total, 1);
    assert_eq!(page.context_total, 1);
    assert_eq!(page.assets[0].asset.asset_id, asset_id);
    assert!(page.assets[0].layout_index < page.context_total);
    Ok(())
}

#[test]
fn migrates_v6_native_paths_conservatively_and_keeps_writer_identity()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root_path = temporary.path().join("library");
    std::fs::create_dir(&root_path)?;
    let image_path = root_path.join("observed.png");
    image::ImageBuffer::from_pixel(16, 16, image::Rgba([1_u8, 2, 3, 255]))
        .save_with_format(&image_path, image::ImageFormat::Png)?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let (root_id, asset_id) = prepare_v6_native_path_fixture(&database_path, &root_path)?;

    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_native_path_fixture_counts(&store.connection)?;
    assert_eq!(
        store
            .connection
            .query_row("SELECT id FROM roots WHERE id = ?1", [root_id], |row| row
                .get::<_, Uuid>(0))?,
        root_id
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT id FROM assets WHERE id = ?1", [asset_id], |row| row
                .get::<_, Uuid>(0))?,
        asset_id
    );
    let (observed_location_id, observed_key, observed_verified): (Uuid, Vec<u8>, i64) =
        store.connection.query_row(
            "SELECT location_id, relative_path_key, path_key_verified
         FROM asset_locations WHERE root_id = ?1 AND relative_path = 'observed.png'",
            [root_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    assert_eq!(
        NativePathKey::from_blob(observed_key)?.to_path_buf()?,
        PathBuf::from("observed.png")
    );
    assert_eq!(observed_verified, 1);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(DISTINCT location_id) FROM asset_locations",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        3
    );
    let (missing_key, missing_verified): (Option<Vec<u8>>, i64) = store.connection.query_row(
        "SELECT relative_path_key, path_key_verified
         FROM asset_locations WHERE root_id = ?1 AND relative_path = 'missing.png'",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(missing_key, None);
    assert_eq!(missing_verified, 0);
    let (lossy_key, lossy_verified): (Option<Vec<u8>>, i64) = store.connection.query_row(
        "SELECT relative_path_key, path_key_verified
         FROM asset_locations WHERE root_id = ?1 AND relative_path = 'lossy�.png'",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(lossy_key, None);
    assert_eq!(lossy_verified, 0);
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;

    let mut report =
        atlas_library_scanner::scan_root(&root_path, atlas_library_scanner::ScanOptions::default())?;
    report.root_id = root_id;
    report.reconciliation_safe = false;
    for scanned in &mut report.assets {
        scanned.root_id = root_id;
        scanned.asset_id = asset_id;
    }
    store.apply_scan_report(&report)?;
    store.apply_scan_report(&report)?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: report.assets[0].asset_id,
        root_id: report.root_id,
        relative_path: PathBuf::from("observed.png"),
        file_id: Some("manual-file-id".to_owned()),
        byte_size: 32,
        modified_at: 2,
        last_seen_at: 2,
    })?;
    let (location_id_after, key_len_after, display_after, verified_after, exact_cleared): (
        Uuid,
        i64,
        String,
        i64,
        i64,
    ) = store.connection.query_row(
        "SELECT location_id, length(relative_path_key), relative_path_display, path_key_verified,
                    modified_at_seconds IS NULL AND modified_at_nanoseconds IS NULL
             FROM asset_locations WHERE root_id = ?1 AND relative_path = 'observed.png'",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
    )?;
    assert_eq!(location_id_after, observed_location_id);
    assert!(key_len_after > 0);
    assert_eq!(display_after, "observed.png");
    assert_eq!(verified_after, 1);
    assert_eq!(exact_cleared, 1);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| row
                .get::<_, i64>(0))?,
        3
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_search", [], |row| row
                .get::<_, i64>(0))?,
        1
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM active_root_scans", [], |row| row
                .get::<_, i64>(0))?,
        1
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    drop(store);

    let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(
        temporary.path().join("catalog.sqlite3"),
    ))?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = ?1",
            [CURRENT_SCHEMA_VERSION],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    Ok(())
}

#[test]
fn native_path_backfill_never_commits_colliding_platform_keys() -> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root_path = temporary.path().join("library");
    std::fs::create_dir_all(root_path.join("a"))?;
    std::fs::write(root_path.join("a/b.png"), b"fixture")?;
    #[cfg(unix)]
    std::fs::write(root_path.join(r"a\b.png"), b"fixture")?;

    let database_path = temporary.path().join("catalog.sqlite3");
    let (root_id, asset_id) = prepare_v6_native_path_fixture(&database_path, &root_path)?;
    let connection = Connection::open(&database_path)?;
    for relative_path in ["a/b.png", r"a\b.png"] {
        connection.execute(
            "INSERT INTO asset_locations (
               asset_id, root_id, relative_path, byte_size, modified_at, last_seen_at,
               asset_id_search
             ) VALUES (?1, ?2, ?3, 7, 1, 1, ?4)",
            params![asset_id, root_id, relative_path, asset_id.to_string()],
        )?;
    }
    drop(connection);

    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    let rows = {
        let mut statement = store.connection.prepare(
            "SELECT relative_path, relative_path_key, path_key_verified
             FROM asset_locations
             WHERE root_id = ?1 AND relative_path IN (?2, ?3)
             ORDER BY relative_path",
        )?;
        statement
            .query_map(params![root_id, "a/b.png", r"a\b.png"], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<Vec<u8>>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    assert_eq!(rows.len(), 2);

    #[cfg(windows)]
    assert!(
        rows.iter()
            .all(|(_, key, verified)| key.is_none() && *verified == 0),
        "Windows separator aliases must remain explicitly unverified"
    );
    #[cfg(unix)]
    {
        assert!(
            rows.iter()
                .all(|(_, key, verified)| key.is_some() && *verified == 1),
            "Unix backslashes are ordinary filename bytes"
        );
        assert_ne!(rows[0].1, rows[1].1);
    }
    store.quick_check()?;
    Ok(())
}

#[test]
fn v7_faults_roll_back_v6_and_retry_idempotently() -> Result<(), Box<dyn std::error::Error>> {
    for fault_step in [
        NativePathMigrationStep::NativeBackfill,
        NativePathMigrationStep::NativeReplacement,
    ] {
        let temporary = tempfile::tempdir()?;
        let root_path = temporary.path().join("library");
        std::fs::create_dir(&root_path)?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let (root_id, asset_id) = prepare_v6_native_path_fixture(&database_path, &root_path)?;
        let mut connection = Connection::open(&database_path)?;
        configure_connection(&connection, false)?;
        let failure = apply_migrations_with_hook(&mut connection, false, &mut |step| {
            if step == fault_step {
                return Err(CatalogError::IntegrityCheckFailed("injected v7 fault".to_owned()));
            }
            Ok(())
        });
        assert!(failure.is_err());
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0),)?,
            SCAN_LEASE_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row("SELECT COUNT(*) FROM asset_locations", [], |row| row
                .get::<_, i64>(0))?,
            3
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('asset_locations_v6', 'asset_locations_v7')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('roots') WHERE name = 'path_key'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name IN (
                   'asset_locations_path_unique',
                   'asset_locations_file_id_idx',
                   'asset_locations_root_seen_idx',
                   'asset_locations_root_search_idx',
                   'asset_locations_root_layout_idx',
                   'asset_locations_root_scan_idx'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            6
        );
        assert_native_path_fixture_counts(&connection)?;
        assert_eq!(
            connection.query_row("SELECT id FROM roots WHERE id = ?1", [root_id], |row| row
                .get::<_, Uuid>(0))?,
            root_id
        );
        assert_eq!(
            connection.query_row("SELECT id FROM assets WHERE id = ?1", [asset_id], |row| row
                .get::<_, Uuid>(0))?,
            asset_id
        );
        assert!(foreign_key_check_is_clean(&connection)?);
        let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        assert_eq!(quick_check, "ok");
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            reopened
                .connection
                .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| row
                    .get::<_, i64>(0))?,
            3
        );
    }
    Ok(())
}

#[test]
fn empty_catalog_creates_v8_snapshot_staging_schema() -> Result<(), CatalogError> {
    let store = CatalogStore::open_in_memory(false)?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'scan_observations'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn migrates_v7_to_v8_without_text_path_uniques_and_preserves_locations()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root_path = temporary.path().join("library");
    std::fs::create_dir(&root_path)?;
    std::fs::write(root_path.join("observed.png"), b"fixture")?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let (root_id, _asset_id, scan_id) = prepare_v7_snapshot_fixture(&database_path, &root_path)?;
    let mut connection = Connection::open(&database_path)?;
    configure_connection(&connection, false)?;
    let location_ids = {
        let mut statement =
            connection.prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?;
        statement
            .query_map([], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let root_path_key: Vec<u8> =
        connection.query_row("SELECT path_key FROM roots WHERE id = ?1", [root_id], |row| {
            row.get(0)
        })?;
    let duplicate_root_id = Uuid::from_u128(0x400);
    connection.execute(
        "INSERT INTO roots (
           id, path, path_key, path_display, directory_file_id_key, path_key_verified, volume_id, created_at
         ) VALUES (?1, ?2, ?3, ?4, NULL, 1, NULL, 1)",
        params![
            duplicate_root_id,
            root_path.join("legacy-duplicate").to_string_lossy(),
            &root_path_key,
            root_path.join("legacy-duplicate").to_string_lossy(),
        ],
    )?;

    apply_migrations_with_hook(&mut connection, false, &mut |_| Ok(()))?;
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        CURRENT_SCHEMA_VERSION
    );
    let migrated_location_ids = {
        let mut statement =
            connection.prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?;
        statement
            .query_map([], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    assert_eq!(migrated_location_ids, location_ids);
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM roots WHERE id IN (?1, ?2) AND path_key IS NULL AND path_key_verified = 0",
            params![root_id, duplicate_root_id],
            |row| row.get::<_, i64>(0),
        )?,
        2
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name = 'asset_locations_path_unique'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name IN (
               'asset_locations_native_key_unique', 'asset_locations_file_id_key_idx',
               'asset_locations_asset_id_idx',
               'asset_locations_root_layout_idx', 'asset_locations_root_display_layout_idx',
               'roots_native_path_key_unique',
               'scan_observations_scan_file_id_key_idx'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        7
    );

    let observed_path_key: Vec<u8> = connection.query_row(
        "SELECT relative_path_key FROM asset_locations
         WHERE root_id = ?1 AND relative_path = 'observed.png'",
        [root_id],
        |row| row.get(0),
    )?;
    let second_asset_id = Uuid::from_u128(0x500);
    connection.execute(
        "INSERT INTO assets (id, media_type, width, height, created_at, updated_at)
         VALUES (?1, 'image/png', 1, 1, 1, 1)",
        [second_asset_id],
    )?;
    // The same display text is no longer a database identity when it has no exact key.
    connection.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at
         ) VALUES (?1, ?2, ?3, 'observed.png', NULL, 'observed.png', NULL, NULL, 0, 1, 1, 1)",
        params![Uuid::new_v4(), second_asset_id, root_id],
    )?;
    let native_collision = connection.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at
         ) VALUES (?1, ?2, ?3, 'native-clash.png', ?4, 'native-clash.png', NULL, NULL, 1, 1, 1, 1)",
        params![Uuid::new_v4(), second_asset_id, root_id, observed_path_key],
    );
    assert!(native_collision.is_err());

    // A native file identity is a rename/hardlink hint, never a unique location identity.
    for display in ["hardlink-a.png", "hardlink-b.png"] {
        connection.execute(
            "INSERT INTO asset_locations (
               location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
               file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at
             ) VALUES (?1, ?2, ?3, ?4, NULL, ?4, NULL, X'F1', 0, 1, 1, 1)",
            params![Uuid::new_v4(), second_asset_id, root_id, display],
        )?;
    }
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM asset_locations WHERE root_id = ?1 AND file_id_key = X'F1'",
            [root_id],
            |row| row.get::<_, i64>(0),
        )?,
        2
    );

    connection.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
           byte_size, modified_at, media_type, width, height
         ) VALUES (?1, ?2, ?3, 'observed.png', X'01', 1, 1, 'image/png', 1, 1)",
        params![root_id, scan_id, observed_path_key],
    )?;
    assert!(foreign_key_check_is_clean(&connection)?);
    let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    assert_eq!(quick_check, "ok");
    Ok(())
}

#[test]
fn upgrades_existing_v8_database_with_asset_owner_index_used_by_missing_lookup()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root_path = temporary.path().join("library");
    std::fs::create_dir(&root_path)?;
    std::fs::write(root_path.join("observed.png"), b"fixture")?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let (_root_id, asset_id, _scan_id) = prepare_v7_snapshot_fixture(&database_path, &root_path)?;
    let mut connection = Connection::open(&database_path)?;
    configure_connection(&connection, false)?;
    apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        SNAPSHOT_STAGING_MIGRATION_VERSION
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name = 'asset_locations_asset_id_idx'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    drop(connection);

    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    let query_plan = {
        let mut statement = store
            .connection
            .prepare("EXPLAIN QUERY PLAN SELECT 1 FROM asset_locations WHERE asset_id = ?1 LIMIT 1")?;
        statement
            .query_map([asset_id], |row| row.get::<_, String>(3))?
            .collect::<Result<Vec<_>, _>>()?
    };
    assert!(
        query_plan
            .iter()
            .any(|detail| detail.contains("asset_locations_asset_id_idx")),
        "missing-state lookup did not use owner index: {query_plan:?}"
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn upgrades_existing_v9_cache_entries_with_nullable_source_fingerprints()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root_path = temporary.path().join("library");
    std::fs::create_dir(&root_path)?;
    std::fs::write(root_path.join("observed.png"), b"fixture")?;
    let database_path = temporary.path().join("catalog.sqlite3");
    prepare_v7_snapshot_fixture(&database_path, &root_path)?;
    let mut connection = Connection::open(&database_path)?;
    configure_connection(&connection, false)?;
    apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
    apply_migration(
        &mut connection,
        LOCATION_OWNER_INDEX_MIGRATION_VERSION,
        include_str!("../migrations/0009_asset_location_owner_index.sql"),
    )?;
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        LOCATION_OWNER_INDEX_MIGRATION_VERSION
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('cache_entries')
             WHERE name IN (
               'source_location_id', 'source_file_id_key', 'source_byte_size', 'source_modified_at'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    drop(connection);

    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('cache_entries')
             WHERE name IN (
               'source_location_id', 'source_file_id_key', 'source_byte_size', 'source_modified_at'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        4
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT source_location_id IS NULL
               AND source_file_id_key IS NULL
               AND source_byte_size IS NULL
               AND source_modified_at IS NULL
             FROM cache_entries WHERE cache_key = 'fixture-preview'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    drop(store);

    let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn upgrades_existing_v10_database_with_recoverable_rename_journal() -> Result<(), Box<dyn std::error::Error>>
{
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    store.connection.execute_batch(
        "DROP TABLE rename_entries;
         DROP TABLE rename_operations;
         DELETE FROM schema_migrations WHERE version IN (11, 12);",
    )?;
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version IN (11, 12)",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    drop(store);

    let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table' AND name IN ('rename_operations', 'rename_entries')",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        2
    );
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name IN (
               'rename_operations_active_root_unique', 'rename_operations_state_updated_idx',
               'rename_entries_state_idx', 'rename_entries_location_idx',
               'rename_operations_parent_idx', 'rename_operations_live_undo_parent_unique'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        6
    );
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'trigger' AND name IN (
               'rename_operations_state_transition', 'rename_entries_state_transition',
               'rename_operations_provenance_immutable',
               'rename_operations_legacy_insert_forbidden'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        4
    );
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    drop(reopened);

    let reopened_again = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
    assert_eq!(reopened_again.schema_version()?, CURRENT_SCHEMA_VERSION);
    reopened_again.quick_check()?;
    Ok(())
}

#[test]
fn upgrades_v11_lineage_additively_and_preserves_legacy_rows() -> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v11_catalog(&database_path)?;
    let operation_id = Uuid::new_v4();
    insert_v11_rename_operation(
        &connection,
        operation_id,
        Uuid::new_v4(),
        RenameOperationState::Cancelled,
    )?;
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        RENAME_JOURNAL_MIGRATION_VERSION
    );

    apply_migration(
        &mut connection,
        RENAME_LINEAGE_MIGRATION_VERSION,
        include_str!("../migrations/0012_rename_lineage.sql"),
    )?;

    assert_eq!(
        connection.query_row(
            "SELECT operation_kind, parent_operation_id IS NULL
             FROM rename_operations WHERE operation_id = ?1",
            [operation_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )?,
        ("legacy".to_owned(), 1)
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('rename_operations')
             WHERE name IN ('operation_kind', 'parent_operation_id')",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        2
    );
    for assignment in [
        "operation_id = X'00000000000000000000000000000001'",
        "root_id = X'00000000000000000000000000000002'",
        "operation_kind = 'forward'",
        "parent_operation_id = X'00000000000000000000000000000003'",
        "plan_hash = zeroblob(32)",
        "analysis_hash = zeroblob(32)",
        "entry_count = 2",
        "created_at_ms = 9",
    ] {
        assert!(
            connection
                .execute(
                    &format!("UPDATE rename_operations SET {assignment} WHERE operation_id = ?1"),
                    [operation_id],
                )
                .is_err(),
            "persisted rename provenance accepted mutation: {assignment}"
        );
    }
    assert!(
        insert_v11_rename_operation(
            &connection,
            Uuid::new_v4(),
            Uuid::new_v4(),
            RenameOperationState::Cancelled,
        )
        .is_err(),
        "new inserts must not inherit the Legacy migration default"
    );
    assert!(foreign_key_check_is_clean(&connection)?);
    let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    assert_eq!(quick_check, "ok");
    drop(connection);

    let config = CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    };
    let reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened.connection.query_row(
            "SELECT operation_kind FROM rename_operations WHERE operation_id = ?1",
            [operation_id],
            |row| row.get::<_, String>(0),
        )?,
        "legacy"
    );
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    drop(reopened);
    let reopened_again = CatalogStore::open(&config)?;
    assert_eq!(reopened_again.schema_version()?, CURRENT_SCHEMA_VERSION);
    Ok(())
}

#[test]
fn v12_lineage_migration_rolls_back_atomically_and_retries_on_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v11_catalog(&database_path)?;
    let faulty_migration = format!(
        "{}\nSELECT missing_column FROM rename_operations;",
        include_str!("../migrations/0012_rename_lineage.sql")
    );

    assert!(
        apply_migration(
            &mut connection,
            RENAME_LINEAGE_MIGRATION_VERSION,
            &faulty_migration,
        )
        .is_err()
    );
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        RENAME_JOURNAL_MIGRATION_VERSION
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('rename_operations')
             WHERE name IN ('operation_kind', 'parent_operation_id')",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE name IN (
               'rename_operations_parent_idx', 'rename_operations_live_undo_parent_unique',
               'rename_operations_provenance_immutable',
               'rename_operations_legacy_insert_forbidden'
             )",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    assert!(foreign_key_check_is_clean(&connection)?);
    let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    assert_eq!(quick_check, "ok");
    drop(connection);

    let config = CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    };
    let reopened = CatalogStore::open(&config)?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn upgrades_v12_scan_fingerprints_additively_and_rejects_partial_pairs()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v12_catalog(&database_path)?;
    let root_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();
    let location_id = Uuid::new_v4();
    let scan_id = Uuid::new_v4();
    connection.execute(
        "INSERT INTO roots (id, path, created_at) VALUES (?1, '/legacy-v12', 1)",
        [root_id],
    )?;
    connection.execute(
        "INSERT INTO assets (id, media_type, width, height, created_at, updated_at)
         VALUES (?1, 'image/png', 8, 8, 1, 1)",
        [asset_id],
    )?;
    connection.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_display,
           byte_size, modified_at, last_seen_at
         ) VALUES (?1, ?2, ?3, 'legacy.png', 'legacy.png', 12, 1234, 2)",
        params![location_id, asset_id, root_id],
    )?;
    connection.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
         ) VALUES (?1, 1, 2, 1, 0)",
        [root_id],
    )?;
    connection.execute(
        "INSERT INTO active_root_scans (
           root_id, scan_id, started_at, lease_expires_at, processed_count, total_count,
           discovered_count, issue_count
         ) VALUES (?1, ?2, 3, 9999999999999, 0, 1, 0, 0)",
        params![root_id, scan_id],
    )?;
    connection.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, byte_size, modified_at
         ) VALUES (?1, ?2, X'01', 'legacy.png', 12, 1234)",
        params![root_id, scan_id],
    )?;

    apply_migration(
        &mut connection,
        SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        include_str!("../migrations/0013_scan_source_fingerprint.sql"),
    )?;
    assert_eq!(
        connection.query_row(
            "SELECT modified_at_seconds IS NULL, modified_at_nanoseconds IS NULL
             FROM asset_locations WHERE location_id = ?1",
            [location_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?,
        (1, 1)
    );
    assert_eq!(
        connection.query_row(
            "SELECT modified_at_seconds IS NULL, modified_at_nanoseconds IS NULL
             FROM scan_observations WHERE scan_id = ?1",
            [scan_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?,
        (1, 1)
    );
    assert_eq!(
        connection.query_row(
            "SELECT last_completed_scan_id IS NULL FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );

    for assignment in [
        "modified_at_seconds = 1, modified_at_nanoseconds = NULL",
        "modified_at_seconds = NULL, modified_at_nanoseconds = 1",
        "modified_at_seconds = 1, modified_at_nanoseconds = 1000000000",
    ] {
        assert!(
            connection
                .execute(
                    &format!("UPDATE asset_locations SET {assignment} WHERE location_id = ?1"),
                    [location_id],
                )
                .is_err(),
            "asset location accepted invalid exact timestamp: {assignment}"
        );
        assert!(
            connection
                .execute(
                    &format!("UPDATE scan_observations SET {assignment} WHERE scan_id = ?1"),
                    [scan_id],
                )
                .is_err(),
            "scan observation accepted invalid exact timestamp: {assignment}"
        );
    }
    connection.execute(
        "UPDATE asset_locations
         SET modified_at_seconds = 1, modified_at_nanoseconds = 234567890
         WHERE location_id = ?1",
        [location_id],
    )?;
    connection.execute(
        "UPDATE scan_observations
         SET modified_at_seconds = 1, modified_at_nanoseconds = 234567890
         WHERE scan_id = ?1",
        [scan_id],
    )?;
    assert!(
        connection
            .execute(
                "UPDATE root_scan_state SET last_completed_scan_id = X'01' WHERE root_id = ?1",
                [root_id],
            )
            .is_err()
    );
    assert!(foreign_key_check_is_clean(&connection)?);
    let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    assert_eq!(quick_check, "ok");
    drop(connection);

    let reopened = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn v13_scan_fingerprint_migration_rolls_back_atomically_and_retries_on_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v12_catalog(&database_path)?;
    let faulty_migration = format!(
        "{}\nSELECT missing_column FROM asset_locations;",
        include_str!("../migrations/0013_scan_source_fingerprint.sql")
    );
    assert!(
        apply_migration(
            &mut connection,
            SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
            &faulty_migration,
        )
        .is_err()
    );
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        RENAME_LINEAGE_MIGRATION_VERSION
    );
    for (table, columns) in [
        ("asset_locations", "modified_at_seconds','modified_at_nanoseconds"),
        (
            "scan_observations",
            "modified_at_seconds','modified_at_nanoseconds",
        ),
        ("root_scan_state", "last_completed_scan_id"),
    ] {
        let count = connection.query_row(
            &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name IN ('{columns}')"),
            [],
            |row| row.get::<_, i64>(0),
        )?;
        assert_eq!(count, 0, "partial v13 columns survived rollback in {table}");
    }
    drop(connection);

    let reopened = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn rename_journal_enforces_recovery_constraints_and_root_exclusivity()
-> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    let root_id = Uuid::from_u128(0x11_0001);
    let first_operation_id = Uuid::from_u128(0x11_0002);
    insert_rename_operation(
        &store.connection,
        first_operation_id,
        root_id,
        RenameOperationState::Prepared,
    )?;
    insert_rename_entry(&store.connection, first_operation_id, RenameEntryState::Planned)?;

    let second_operation_id = Uuid::from_u128(0x11_0003);
    assert!(
        insert_rename_operation(
            &store.connection,
            second_operation_id,
            root_id,
            RenameOperationState::Prepared,
        )
        .is_err(),
        "a root with unresolved recovery state accepted a concurrent rename"
    );
    assert!(
        store
            .connection
            .execute(
                "UPDATE rename_operations SET state = 'completed' WHERE operation_id = ?1",
                [first_operation_id],
            )
            .is_err(),
        "the journal accepted a prepared-to-completed state jump"
    );
    assert!(
        store
            .connection
            .execute(
                "UPDATE rename_entries SET state = 'completed'
                 WHERE operation_id = ?1 AND entry_index = 0",
                [first_operation_id],
            )
            .is_err(),
        "the journal accepted a planned-to-completed entry jump"
    );
    store.connection.execute(
        "UPDATE rename_entries SET state = 'cancelled'
         WHERE operation_id = ?1 AND entry_index = 0",
        [first_operation_id],
    )?;
    store.connection.execute(
        "UPDATE rename_operations SET state = 'cancelled' WHERE operation_id = ?1",
        [first_operation_id],
    )?;
    insert_rename_operation(
        &store.connection,
        second_operation_id,
        root_id,
        RenameOperationState::Prepared,
    )?;

    assert!(
        store
            .connection
            .execute(
                "INSERT INTO rename_entries (
                   operation_id, entry_index, publish_order, asset_id, location_id,
                   source_path_key, target_path_key, staging_path_key, source_file_id_key,
                   source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
                   transition_kind, state, updated_at_ms
                 ) VALUES (
                   ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04', 5, 6, 7,
                   'rename', 'planned', 10
                 )",
                params![Uuid::from_u128(0x11_ffff), Uuid::new_v4(), Uuid::new_v4()],
            )
            .is_err(),
        "the journal accepted an orphan entry"
    );
    assert!(
        store
            .connection
            .execute(
                "INSERT INTO rename_entries (
                   operation_id, entry_index, publish_order, asset_id, location_id,
                   source_path_key, target_path_key, staging_path_key, source_file_id_key,
                   source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
                   transition_kind, state, post_file_id_key, updated_at_ms
                 ) VALUES (
                   ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04', 5, 6, 7,
                   'rename', 'planned', X'05', 10
                 )",
                params![second_operation_id, Uuid::new_v4(), Uuid::new_v4()],
            )
            .is_err(),
        "the journal accepted a partial post-operation fingerprint"
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn rename_lineage_loaders_reject_semantically_invalid_parent_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let parent_operation_id = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        parent_operation_id,
        Uuid::new_v4(),
        RenameOperationState::Completed,
        RenameOperationLineage::Forward,
    )?;
    let incompatible_root_id = Uuid::new_v4();
    let child_operation_id = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        child_operation_id,
        incompatible_root_id,
        RenameOperationState::Prepared,
        RenameOperationLineage::Undo { parent_operation_id },
    )?;
    assert!(matches!(
        store.load_unresolved_rename_operations(),
        Err(CatalogError::MalformedRenameJournal)
    ));
    store.connection.execute(
        "DELETE FROM rename_operations WHERE operation_id = ?1",
        [child_operation_id],
    )?;

    let completed_child_id = Uuid::new_v4();
    insert_rename_operation_with_lineage(
        &store.connection,
        completed_child_id,
        incompatible_root_id,
        RenameOperationState::Completed,
        RenameOperationLineage::Undo { parent_operation_id },
    )?;
    insert_rename_entry(&store.connection, completed_child_id, RenameEntryState::Completed)?;
    assert!(matches!(
        store.completed_rename_operation(completed_child_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    assert!(matches!(
        store.terminal_rename_operation(completed_child_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    assert!(matches!(
        store.completed_rename_operation_evidence(completed_child_id),
        Err(CatalogError::MalformedRenameJournal)
    ));
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn sqlite_and_rust_rename_transition_graphs_are_identical() -> Result<(), Box<dyn std::error::Error>> {
    let store = CatalogStore::open_in_memory(false)?;
    let mut sequence = 0_u128;

    for from in RenameOperationState::ALL {
        for to in RenameOperationState::ALL {
            sequence += 1;
            let operation_id = Uuid::from_u128(0x12_0000 + sequence);
            let root_id = Uuid::from_u128(0x13_0000 + sequence);
            insert_rename_operation(&store.connection, operation_id, root_id, from)?;
            let accepted = store
                .connection
                .execute(
                    "UPDATE rename_operations SET state = ?2 WHERE operation_id = ?1",
                    params![operation_id, to.storage_code()],
                )
                .is_ok();
            assert_eq!(accepted, from.can_transition_to(to), "{from:?} -> {to:?}");
            store.connection.execute(
                "DELETE FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
            )?;
        }
    }

    for from in RenameEntryState::ALL {
        for to in RenameEntryState::ALL {
            sequence += 1;
            let operation_id = Uuid::from_u128(0x14_0000 + sequence);
            let root_id = Uuid::from_u128(0x15_0000 + sequence);
            insert_rename_operation(
                &store.connection,
                operation_id,
                root_id,
                RenameOperationState::Prepared,
            )?;
            insert_rename_entry(&store.connection, operation_id, from)?;
            let accepted = store
                .connection
                .execute(
                    "UPDATE rename_entries SET state = ?2
                     WHERE operation_id = ?1 AND entry_index = 0",
                    params![operation_id, to.storage_code()],
                )
                .is_ok();
            assert_eq!(accepted, from.can_transition_to(to), "{from:?} -> {to:?}");
            store.connection.execute(
                "DELETE FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
            )?;
        }
    }

    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn v8_faults_roll_back_v7_and_retry_idempotently() -> Result<(), Box<dyn std::error::Error>> {
    for fault_step in [
        NativePathMigrationStep::SnapshotBackfill,
        NativePathMigrationStep::SnapshotReplacement,
    ] {
        let temporary = tempfile::tempdir()?;
        let root_path = temporary.path().join("library");
        std::fs::create_dir(&root_path)?;
        std::fs::write(root_path.join("observed.png"), b"fixture")?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let (root_id, _, _) = prepare_v7_snapshot_fixture(&database_path, &root_path)?;
        let mut connection = Connection::open(&database_path)?;
        configure_connection(&connection, false)?;
        let original_location_ids = {
            let mut statement =
                connection.prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?;
            statement
                .query_map([], |row| row.get::<_, Uuid>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let original_location_indexes = {
            let mut statement = connection.prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'index' AND tbl_name = 'asset_locations' AND sql IS NOT NULL
                 ORDER BY name",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let failure = apply_migrations_with_hook(&mut connection, false, &mut |step| {
            if step == fault_step {
                return Err(CatalogError::IntegrityCheckFailed("injected v8 fault".to_owned()));
            }
            Ok(())
        });
        assert!(failure.is_err());
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            7
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('asset_locations_v7', 'asset_locations_v8', 'scan_observations')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        let restored_location_ids = {
            let mut statement =
                connection.prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?;
            statement
                .query_map([], |row| row.get::<_, Uuid>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        assert_eq!(restored_location_ids, original_location_ids);
        let restored_location_indexes = {
            let mut statement = connection.prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'index' AND tbl_name = 'asset_locations' AND sql IS NOT NULL
                 ORDER BY name",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        assert_eq!(restored_location_indexes, original_location_indexes);
        assert_eq!(
            connection.query_row("SELECT COUNT(*) FROM roots WHERE id = ?1", [root_id], |row| {
                row.get::<_, i64>(0)
            })?,
            1
        );
        assert!(foreign_key_check_is_clean(&connection)?);
        let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        assert_eq!(quick_check, "ok");
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        let migrated_location_ids = {
            let mut statement = reopened
                .connection
                .prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?;
            statement
                .query_map([], |row| row.get::<_, Uuid>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        assert_eq!(migrated_location_ids, original_location_ids);
        drop(reopened);
        let reopened_again = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
        assert_eq!(reopened_again.schema_version()?, CURRENT_SCHEMA_VERSION);
    }
    Ok(())
}

#[test]
fn expired_takeover_cascades_staged_observations() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};

    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = ScanSession::start_with_id(directory.path(), ScanOptions::default(), Uuid::from_u128(0x601))?;
    let first_progress = first.progress();
    store.begin_scan_at(&first_progress, 10, 100)?;
    let staged_path_key = NativePathKey::from_relative_path(Path::new("staged.png"))?;
    let incoherent_decode = store.connection.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
           byte_size, modified_at, media_type, width, height
         ) VALUES (?1, ?2, ?3, 'staged.png', NULL, 1, 1, 'image/png', NULL, NULL)",
        params![
            first_progress.root_id,
            first_progress.scan_id,
            staged_path_key.as_blob()
        ],
    );
    assert!(incoherent_decode.is_err());
    store.connection.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
           byte_size, modified_at, media_type, width, height
         ) VALUES (?1, ?2, ?3, 'staged.png', X'01', 1, 1, 'image/png', 1, 1)",
        params![
            first_progress.root_id,
            first_progress.scan_id,
            staged_path_key.as_blob()
        ],
    )?;
    // Renewing the same owner must not replace its composite FK parent.
    store.begin_scan_at(&first_progress, 20, 100)?;
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        1
    );

    let second =
        ScanSession::start_with_id(directory.path(), ScanOptions::default(), Uuid::from_u128(0x602))?;
    let claim = store.begin_scan_at(&second.progress(), 100, 200)?;
    assert_eq!(claim.recovered_scan_id, Some(first_progress.scan_id));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        0
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT scan_id FROM active_root_scans WHERE root_id = ?1",
            [second.progress().root_id],
            |row| row.get::<_, Uuid>(0),
        )?,
        second.progress().scan_id
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn lossily_identical_native_roots_keep_distinct_durable_ids() -> Result<(), Box<dyn std::error::Error>> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    use atlas_library_scanner::{ScanOptions, ScanSession};

    let temporary = tempfile::tempdir()?;
    let first_path = temporary.path().join(OsString::from_vec(b"root-\x80".to_vec()));
    let second_path = temporary.path().join(OsString::from_vec(b"root-\x81".to_vec()));
    let template =
        ScanSession::start_with_id(temporary.path(), ScanOptions::default(), Uuid::from_u128(0x701))?;
    let mut first = template.progress();
    first.root_path_key = NativePathKey::from_absolute_path(&first_path)?;
    first.root_path_display = first.root_path_key.display_lossy();
    first.root_path = first.root_path_display.clone();
    first.root_file_id_key = None;
    let mut second = first.clone();
    second.scan_id = Uuid::from_u128(0x702);
    second.root_path_key = NativePathKey::from_absolute_path(&second_path)?;
    second.root_path_display = second.root_path_key.display_lossy();
    second.root_path = second.root_path_display.clone();
    assert_eq!(first.root_path_display, second.root_path_display);
    assert_eq!(first.root_id, second.root_id);

    let mut store = CatalogStore::open_in_memory(false)?;
    let first_claim = store.begin_scan_at(&first, 10, 100)?;
    let second_claim = store.begin_scan_at(&second, 10, 100)?;
    assert_ne!(first_claim.root_id, second_claim.root_id);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM active_root_scans", [], |row| row
                .get::<_, i64>(0))?,
        2
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(DISTINCT path) FROM roots", [], |row| row
                .get::<_, i64>(0))?,
        2
    );

    assert!(store.cancel_scan(first_claim.root_id, first.scan_id)?);
    let mut rescan = first.clone();
    rescan.scan_id = Uuid::from_u128(0x703);
    let rescan_claim = store.begin_scan_at(&rescan, 20, 120)?;
    assert_eq!(rescan_claim.root_id, first_claim.root_id);
    assert!(store.cancel_scan(rescan_claim.root_id, rescan.scan_id)?);
    assert!(store.cancel_scan(second_claim.root_id, second.scan_id)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn durable_root_identity_distinguishes_move_from_replacement() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};

    let temporary = tempfile::tempdir()?;
    let session =
        ScanSession::start_with_id(temporary.path(), ScanOptions::default(), Uuid::from_u128(0x711))?;
    let mut original = session.progress();
    let original_identity = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
        volume_serial: 1,
        file_id: [1; 16],
    })?;
    original.root_file_id_key = Some(original_identity);
    let mut store = CatalogStore::open_in_memory(false)?;
    let original_claim = store.begin_scan_at(&original, 10, 100)?;
    assert!(store.cancel_scan(original_claim.root_id, original.scan_id)?);

    let moved_path = temporary.path().join("moved");
    let mut moved = original.clone();
    moved.scan_id = Uuid::from_u128(0x712);
    moved.root_path_key = NativePathKey::from_absolute_path(&moved_path)?;
    moved.root_path_display = moved.root_path_key.display_lossy();
    moved.root_path = moved.root_path_display.clone();
    let moved_claim = store.begin_scan_at(&moved, 20, 120)?;
    assert_eq!(moved_claim.root_id, original_claim.root_id);
    assert!(store.cancel_scan(moved_claim.root_id, moved.scan_id)?);

    let replacement_identity = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
        volume_serial: 1,
        file_id: [2; 16],
    })?;
    let mut replacement = moved.clone();
    replacement.scan_id = Uuid::from_u128(0x713);
    replacement.root_file_id_key = Some(replacement_identity);
    let replacement_claim = store.begin_scan_at(&replacement, 30, 130)?;
    assert_ne!(replacement_claim.root_id, original_claim.root_id);
    assert_eq!(
        store.connection.query_row(
            "SELECT path_key IS NULL AND path_key_verified = 0 FROM roots WHERE id = ?1",
            [original_claim.root_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert!(store.cancel_scan(replacement_claim.root_id, replacement.scan_id)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn geometry_update_is_transactional_with_asset_revision() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let asset_id = Uuid::new_v4();
    let mut asset = test_asset(asset_id);
    asset.content_hash = None;
    asset.geometry_revision = 0;
    store.upsert_asset(&asset)?;

    let mut edit = GeometryEdit::default().rotate_clockwise();
    edit.set_straighten(-1.25)?;
    edit.set_crop(Some(NormalizedRect::new(0.1, 0.2, 0.7, 0.6)?))?;
    store.save_geometry_edit(asset_id, &edit, 42)?;

    assert_eq!(store.geometry_edit(asset_id)?, Some(edit));
    Ok(())
}

#[test]
fn upsert_does_not_duplicate_assets() -> Result<(), CatalogError> {
    let store = CatalogStore::open_in_memory(false)?;
    let asset_id = Uuid::new_v4();
    let mut asset = test_asset(asset_id);
    asset.content_hash = None;
    store.upsert_asset(&asset)?;
    asset.rating = 5;
    asset.updated_at = 3;
    store.upsert_asset(&asset)?;

    assert_eq!(store.asset_count()?, 1);
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    Ok(())
}

#[test]
fn applies_scan_lists_assets_and_resolves_preview_cache() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("coast.png");
    let image = image::ImageBuffer::from_pixel(80, 60, image::Rgba([1_u8, 2, 3, 255]));
    image.save_with_format(&image_path, image::ImageFormat::Png)?;
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let summary = store.apply_scan_report(&report)?;
    assert_eq!(summary.discovered_count, 1);

    let asset = &report.assets[0];
    let persisted_file_id_key = store.connection.query_row(
        "SELECT file_id_key FROM asset_locations WHERE asset_id = ?1",
        [asset.asset_id],
        |row| row.get::<_, Option<Vec<u8>>>(0),
    )?;
    assert_eq!(
        persisted_file_id_key,
        asset
            .file_id_key
            .as_ref()
            .map(|file_id_key| file_id_key.as_blob().to_vec())
    );
    let source_location_key: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
        [asset.asset_id],
        |row| row.get(0),
    )?;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "preview-key".to_owned(),
        asset_id: asset.asset_id,
        representation: "preview".to_owned(),
        lod: 320,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba"),
        byte_size: 320,
        source_location_key: Some(source_location_key),
        source_file_id_key: asset.file_id_key.clone(),
        source_byte_size: Some(asset.byte_size),
        source_modified_at_ms: Some(asset.modified_at_ms),
        last_accessed_at: 20,
        created_at: 10,
    })?;

    let page = store.list_browse_assets(report.root_id, 0, 100)?;
    assert_eq!(page.total, 1);
    assert_eq!(page.assets[0].file_name, "coast.png");
    let resolved = store.resolve_native_location(asset.asset_id, page.assets[0].location_key)?;
    assert_eq!(resolved.root_id, report.root_id);
    assert_eq!(resolved.path, image_path.canonicalize()?);
    assert_eq!(resolved.expected_byte_size, asset.byte_size);
    assert_eq!(resolved.expected_modified_at_ms, asset.modified_at_ms);
    assert_eq!(resolved.expected_file_id_key, asset.file_id_key);
    assert_eq!(resolved.width, Some(asset.width));
    assert_eq!(resolved.height, Some(asset.height));
    let mismatched_asset_id = Uuid::new_v4();
    let Err(mismatch) = store.resolve_native_location(mismatched_asset_id, page.assets[0].location_key)
    else {
        return Err("mismatched asset resolved a location capability".into());
    };
    assert!(matches!(&mismatch, CatalogError::AssetLocationNotFound));
    let public_error = mismatch.to_string();
    assert!(!public_error.contains(&mismatched_asset_id.to_string()));
    assert!(!public_error.contains(&page.assets[0].location_key.to_string()));
    assert!(!public_error.contains("coast.png"));
    let preview_path = Path::new("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba");
    assert_eq!(
        page.assets[0].preview_cache_path.as_deref(),
        Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba")
    );
    assert!(store.update_asset_classification(asset.asset_id, 5, true, Some("yellow"), 40,)?);
    let classified = store.list_browse_assets(report.root_id, 0, 100)?;
    assert_eq!(classified.assets[0].rating, 5);
    assert!(classified.assets[0].favorite);
    assert_eq!(classified.assets[0].label.as_deref(), Some("yellow"));
    assert!(store.cache_entry_is_current(asset.asset_id, source_location_key, "preview", preview_path)?);
    assert!(store.touch_cache_entry(asset.asset_id, "preview", preview_path, 30)?);
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "older-preview-key".to_owned(),
        asset_id: asset.asset_id,
        representation: "preview".to_owned(),
        lod: 160,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("previews/older.rgba"),
        byte_size: 160,
        source_location_key: Some(source_location_key),
        source_file_id_key: asset.file_id_key.clone(),
        source_byte_size: Some(asset.byte_size),
        source_modified_at_ms: Some(asset.modified_at_ms),
        last_accessed_at: 5,
        created_at: 4,
    })?;
    let cache_entries = store.list_cache_entries_lru("preview")?;
    assert_eq!(cache_entries.len(), 2);
    assert_eq!(cache_entries[0].cache_key, "older-preview-key");
    assert!(store.remove_cache_entry_by_key("older-preview-key")?);
    assert!(store.remove_cache_entry(asset.asset_id, "preview", preview_path)?);
    assert!(!store.cache_entry_is_current(asset.asset_id, source_location_key, "preview", preview_path)?);

    let rotated = store.rotate_asset(asset.asset_id, true, 50)?;
    assert_eq!(rotated.quarter_turns, 1);
    assert_eq!(rotated.revision, 1);
    let rotated_page = store.list_browse_assets(report.root_id, 0, 100)?;
    assert_eq!(rotated_page.assets[0].quarter_turns, 1);
    assert_eq!(rotated_page.assets[0].geometry_revision, 1);
    assert!(rotated_page.assets[0].preview_cache_path.is_none());

    let cropped = store.set_asset_crop_aspect(asset.asset_id, Some(1.0), 60)?;
    assert_eq!(cropped.revision, 2);
    let crop = cropped.crop.ok_or("expected square crop")?;
    assert!((crop.aspect_ratio() - (4.0 / 3.0)).abs() < 1.0e-9);
    let cropped_page = store.list_browse_assets(report.root_id, 0, 100)?;
    assert_eq!(cropped_page.assets[0].crop, Some(crop));
    assert_eq!(cropped_page.assets[0].geometry_revision, 2);

    let reset = store.set_asset_crop_aspect(asset.asset_id, None, 70)?;
    assert_eq!(reset.revision, 3);
    assert!(reset.crop.is_none());
    let reset_page = store.list_browse_assets(report.root_id, 0, 100)?;
    assert!(reset_page.assets[0].crop.is_none());
    assert_eq!(reset_page.assets[0].geometry_revision, 3);

    Ok(())
}

#[test]
fn classification_filters_are_root_scoped_combined_and_paginated_after_filtering()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    for (name, channel) in [
        ("a-red-five.png", 1_u8),
        ("b-yellow-four.png", 2_u8),
        ("c-red-three.png", 3_u8),
        ("d-blue-two.png", 4_u8),
        ("e-unrated.png", 5_u8),
    ] {
        image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
            .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
    }
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;

    let page = store.list_browse_assets(report.root_id, 0, 10)?;
    assert_eq!(page.total, 5);
    for asset in &page.assets {
        let (rating, favorite, label) = match asset.file_name.as_str() {
            "a-red-five.png" => (5, true, Some("red")),
            "b-yellow-four.png" => (4, true, Some("yellow")),
            "c-red-three.png" => (3, false, Some("red")),
            "d-blue-two.png" => (2, true, Some("blue")),
            "e-unrated.png" => (0, false, None),
            unexpected => return Err(format!("unexpected browse fixture {unexpected}").into()),
        };
        assert!(store.update_asset_classification(asset.asset_id, rating, favorite, label, 100)?);
    }

    let minimum_three = BrowseClassificationFilter {
        minimum_rating: Some(3),
        favorite_only: false,
        label: None,
    };
    let minimum_page = store.list_filtered_browse_assets(report.root_id, &minimum_three, 1, 1)?;
    assert_eq!(minimum_page.total, 3);
    assert_eq!(minimum_page.offset, 1);
    assert_eq!(minimum_page.assets[0].file_name, "b-yellow-four.png");
    let layout = store.list_browse_layout(report.root_id, None, &minimum_three)?;
    assert_eq!(layout.len(), minimum_page.total);
    assert_eq!(layout[1].location_key, minimum_page.assets[0].location_key);
    for (index, item) in layout.iter().enumerate() {
        let paged = store.list_filtered_browse_assets(report.root_id, &minimum_three, index, 1)?;
        assert_eq!(item.location_key, paged.assets[0].location_key);
        assert_eq!(item.width, paged.assets[0].width);
        assert_eq!(item.height, paged.assets[0].height);
        assert!(item.display_aspect().is_finite() && item.display_aspect() > 0.0);
    }
    assert!(
        store
            .list_browse_layout(Uuid::new_v4(), None, &minimum_three)?
            .is_empty()
    );

    let combined = BrowseClassificationFilter {
        minimum_rating: Some(4),
        favorite_only: true,
        label: Some("yellow".to_owned()),
    };
    let combined_page = store.list_filtered_browse_assets(report.root_id, &combined, 0, 10)?;
    assert_eq!(combined_page.total, 1);
    assert_eq!(combined_page.assets[0].file_name, "b-yellow-four.png");
    let combined_layout = store.list_browse_layout(report.root_id, None, &combined)?;
    assert_eq!(combined_layout.len(), 1);
    assert_eq!(
        combined_layout[0].location_key,
        combined_page.assets[0].location_key
    );

    let favorites = store.list_filtered_browse_assets(
        report.root_id,
        &BrowseClassificationFilter {
            favorite_only: true,
            ..BrowseClassificationFilter::default()
        },
        0,
        10,
    )?;
    assert_eq!(favorites.total, 3);
    assert_eq!(
        favorites
            .assets
            .iter()
            .map(|asset| asset.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a-red-five.png", "b-yellow-four.png", "d-blue-two.png"]
    );

    let red = store.list_filtered_browse_assets(
        report.root_id,
        &BrowseClassificationFilter {
            label: Some("red".to_owned()),
            ..BrowseClassificationFilter::default()
        },
        0,
        10,
    )?;
    assert_eq!(red.total, 2);
    assert_eq!(
        red.assets
            .iter()
            .map(|asset| asset.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a-red-five.png", "c-red-three.png"]
    );

    for invalid in [0, 6] {
        assert!(matches!(
            store.list_filtered_browse_assets(
                report.root_id,
                &BrowseClassificationFilter {
                    minimum_rating: Some(invalid),
                    ..BrowseClassificationFilter::default()
                },
                0,
                10,
            ),
            Err(CatalogError::InvalidMinimumBrowseRating(value)) if value == invalid
        ));
    }
    Ok(())
}

#[test]
fn browse_sort_reorders_pages_and_layout_together() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    for (name, channel) in [("a.png", 11_u8), ("b.png", 22_u8), ("c.png", 33_u8)] {
        image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
            .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
    }
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    let names = |page: &BrowsePage| {
        page.assets
            .iter()
            .map(|asset| asset.file_name.clone())
            .collect::<Vec<_>>()
    };
    let default_page = store.list_browse_assets(report.root_id, 0, 10)?;
    assert_eq!(names(&default_page), ["a.png", "b.png", "c.png"]);
    let name_desc = store.list_sorted_browse_assets(
        report.root_id,
        &BrowseClassificationFilter::default(),
        BrowseSort {
            field: BrowseSortField::Name,
            direction: BrowseSortDirection::Desc,
        },
        None,
        0,
        10,
    )?;
    assert_eq!(names(&name_desc), ["c.png", "b.png", "a.png"]);
    let ratings = [5_u8, 1, 3];
    for (asset, rating) in default_page.assets.iter().zip(ratings) {
        assert!(store.update_asset_classification(asset.asset_id, rating, false, None, 100)?);
    }
    let rating_desc = store.list_sorted_browse_assets(
        report.root_id,
        &BrowseClassificationFilter::default(),
        BrowseSort {
            field: BrowseSortField::Rating,
            direction: BrowseSortDirection::Desc,
        },
        None,
        0,
        10,
    )?;
    assert_eq!(names(&rating_desc), ["a.png", "c.png", "b.png"]);
    let layout = store.list_sorted_browse_layout(
        report.root_id,
        None,
        &BrowseClassificationFilter::default(),
        BrowseSort {
            field: BrowseSortField::Rating,
            direction: BrowseSortDirection::Desc,
        },
        None,
    )?;
    assert_eq!(layout.len(), rating_desc.total);
    assert_eq!(layout[1].location_key, rating_desc.assets[1].location_key);
    Ok(())
}

#[test]
fn browse_folder_prefix_scopes_pages_and_lists_parent_dirs() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    std::fs::create_dir_all(directory.path().join("travel/italy"))?;
    std::fs::create_dir_all(directory.path().join("home"))?;
    for (name, channel) in [
        ("root.png", 10_u8),
        ("travel/a.png", 20_u8),
        ("travel/b.png", 30_u8),
        ("travel/italy/c.png", 40_u8),
        ("home/desk.png", 50_u8),
    ] {
        image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
            .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
    }
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    let folders = store.list_browse_folders(report.root_id, None)?;
    assert_eq!(
        folders
            .iter()
            .map(|folder| (folder.prefix.as_str(), folder.asset_count))
            .collect::<Vec<_>>(),
        [("home", 1), ("travel", 3), ("travel/italy", 1)]
    );
    let travel = store.list_sorted_browse_assets(
        report.root_id,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        Some("travel"),
        0,
        10,
    )?;
    assert_eq!(
        travel
            .assets
            .iter()
            .map(|asset| asset.file_name.as_str())
            .collect::<Vec<_>>(),
        ["a.png", "b.png", "c.png"]
    );
    assert_eq!(travel.total, 3);
    let italy = store.list_sorted_browse_layout(
        report.root_id,
        None,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        Some("travel/italy"),
    )?;
    assert_eq!(italy.len(), 1);
    Ok(())
}

#[test]
fn manual_collections_are_persistent_root_scoped_and_capability_fenced()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    for (name, channel) in [("a.png", 11_u8), ("b.png", 22_u8), ("c.png", 33_u8)] {
        image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
            .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
    }
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let other_directory = tempfile::tempdir()?;
    image::ImageBuffer::from_pixel(4, 4, image::Rgba([44_u8, 0, 0, 255]))
        .save_with_format(other_directory.path().join("other.png"), image::ImageFormat::Png)?;
    let other_report = atlas_library_scanner::scan_root(
        other_directory.path(),
        atlas_library_scanner::ScanOptions::default(),
    )?;

    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    store.apply_scan_report(&other_report)?;
    assert!(matches!(
        store.create_manual_collection("  ", 1),
        Err(CatalogError::InvalidCollectionName)
    ));
    assert!(matches!(
        store.create_manual_collection("contrôle\ninterdit", 1),
        Err(CatalogError::InvalidCollectionName)
    ));
    assert!(matches!(
        store.create_manual_collection(&"x".repeat(super::collections::MAX_COLLECTION_NAME_CHARS + 1), 1),
        Err(CatalogError::InvalidCollectionName)
    ));

    let collection = store.create_manual_collection("  Sélection client  ", 10)?;
    assert_eq!(collection.name, "Sélection client");
    let page = store.list_browse_assets(report.root_id, 0, 10)?;
    let selected = [page.assets[0].location_key, page.assets[1].location_key];
    assert_eq!(
        store.add_locations_to_manual_collection(report.root_id, collection.id, &selected, 20)?,
        2
    );
    assert_eq!(
        store.add_locations_to_manual_collection(report.root_id, collection.id, &selected, 21)?,
        0
    );
    assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 2);
    assert_eq!(
        store.list_manual_collections(other_report.root_id)?[0].asset_count,
        0
    );

    let collection_page = store.list_manual_collection_assets(
        report.root_id,
        collection.id,
        &BrowseClassificationFilter::default(),
        0,
        10,
    )?;
    assert_eq!(collection_page.total, 2);
    assert_eq!(collection_page.assets.len(), 2);
    let layout = store.list_browse_layout(
        report.root_id,
        Some(collection.id),
        &BrowseClassificationFilter::default(),
    )?;
    assert_eq!(
        layout.iter().map(|item| item.location_key).collect::<Vec<_>>(),
        collection_page
            .assets
            .iter()
            .map(|item| item.location_key)
            .collect::<Vec<_>>()
    );
    assert!(
        store
            .list_browse_layout(
                other_report.root_id,
                Some(collection.id),
                &BrowseClassificationFilter::default()
            )?
            .is_empty()
    );

    assert!(store.update_asset_classification(page.assets[0].asset_id, 5, true, None, 30)?);
    let favorite_page = store.list_manual_collection_assets(
        report.root_id,
        collection.id,
        &BrowseClassificationFilter {
            favorite_only: true,
            ..BrowseClassificationFilter::default()
        },
        0,
        10,
    )?;
    assert_eq!(favorite_page.total, 1);
    assert!(favorite_page.assets[0].favorite);

    let invalid_request = [selected[0], Uuid::new_v4()];
    assert!(matches!(
        store.add_locations_to_manual_collection(report.root_id, collection.id, &invalid_request, 40),
        Err(CatalogError::AssetLocationNotFound)
    ));
    assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 2);

    assert_eq!(
        store.remove_locations_from_manual_collection(report.root_id, collection.id, &[selected[1]], 50)?,
        1
    );
    assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 1);
    assert!(store.delete_manual_collection(collection.id)?);
    assert!(!store.delete_manual_collection(collection.id)?);
    assert!(store.list_manual_collections(report.root_id)?.is_empty());
    assert!(matches!(
        store.list_manual_collection_assets(
            report.root_id,
            collection.id,
            &BrowseClassificationFilter::default(),
            0,
            10,
        ),
        Err(CatalogError::ManualCollectionNotFound(id)) if id == collection.id
    ));
    Ok(())
}

#[test]
fn native_location_resolution_rejects_unknown_and_deleted_keys_without_leaking_context()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("private-source.png");
    image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
        .save_with_format(&image_path, image::ImageFormat::Png)?;
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    let asset_id = report.assets[0].asset_id;
    let page = store.list_browse_assets(report.root_id, 0, 10)?;
    let location_key = page.assets[0].location_key;

    let unknown_location_key = Uuid::new_v4();
    let Err(unknown) = store.resolve_native_location(asset_id, unknown_location_key) else {
        return Err("unknown location capability resolved an asset".into());
    };
    assert!(matches!(&unknown, CatalogError::AssetLocationNotFound));
    assert!(!unknown.to_string().contains(&unknown_location_key.to_string()));

    store.connection.execute(
        "DELETE FROM asset_locations WHERE location_id = ?1",
        [location_key],
    )?;
    let Err(deleted) = store.resolve_native_location(asset_id, location_key) else {
        return Err("deleted location capability resolved an asset".into());
    };
    assert!(matches!(&deleted, CatalogError::AssetLocationNotFound));
    let public_error = deleted.to_string();
    assert!(!public_error.contains(&asset_id.to_string()));
    assert!(!public_error.contains(&location_key.to_string()));
    assert!(!public_error.contains("private-source.png"));
    Ok(())
}

#[test]
fn source_fingerprint_invalidates_a_cache_entry_before_browse_exposes_it()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("source.png");
    image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
        .save_with_format(&image_path, image::ImageFormat::Png)?;
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    let asset = &report.assets[0];
    let page = store.list_browse_assets(report.root_id, 0, 10)?;
    let location_key = page.assets[0].location_key;
    let preview_path = PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba");
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "fingerprinted-preview".to_owned(),
        asset_id: asset.asset_id,
        representation: "preview".to_owned(),
        lod: 160,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: preview_path.clone(),
        byte_size: 64,
        source_location_key: Some(location_key),
        source_file_id_key: asset.file_id_key.clone(),
        source_byte_size: Some(asset.byte_size),
        source_modified_at_ms: Some(asset.modified_at_ms),
        last_accessed_at: 2,
        created_at: 1,
    })?;
    assert!(store.cache_entry_is_current(asset.asset_id, location_key, "preview", &preview_path)?);
    assert_eq!(
        store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
            .preview_cache_path
            .as_deref(),
        Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba")
    );

    store.connection.execute(
        "UPDATE asset_locations SET modified_at = modified_at + 1 WHERE location_id = ?1",
        [location_key],
    )?;
    assert!(!store.cache_entry_is_current(asset.asset_id, location_key, "preview", &preview_path)?);
    assert!(
        store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
            .preview_cache_path
            .is_none()
    );

    let resolved = store.resolve_native_location(asset.asset_id, location_key)?;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "fingerprinted-preview-retagged".to_owned(),
        asset_id: asset.asset_id,
        representation: "preview".to_owned(),
        lod: 160,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: preview_path,
        byte_size: 64,
        source_location_key: Some(resolved.location_key),
        source_file_id_key: resolved.expected_file_id_key,
        source_byte_size: Some(resolved.expected_byte_size),
        source_modified_at_ms: Some(resolved.expected_modified_at_ms),
        last_accessed_at: 3,
        created_at: 3,
    })?;
    assert_eq!(
        store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
            .preview_cache_path
            .as_deref(),
        Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba")
    );
    Ok(())
}

#[test]
fn prefers_a_current_640_preview_for_inspect_bins() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("source.png");
    image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
        .save_with_format(&image_path, image::ImageFormat::Png)?;
    let report =
        atlas_library_scanner::scan_root(directory.path(), atlas_library_scanner::ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&report)?;
    let asset = &report.assets[0];
    let asset_id = asset.asset_id;
    let file_id_key = asset.file_id_key.clone();
    let byte_size = asset.byte_size;
    let modified_at_ms = asset.modified_at_ms;
    let page = store.list_browse_assets(report.root_id, 0, 10)?;
    let location_key = page.assets[0].location_key;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "inspect-160".to_owned(),
        asset_id,
        representation: "preview".to_owned(),
        lod: 160,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba"),
        byte_size: 160,
        source_location_key: Some(location_key),
        source_file_id_key: file_id_key.clone(),
        source_byte_size: Some(byte_size),
        source_modified_at_ms: Some(modified_at_ms),
        last_accessed_at: 8,
        created_at: 1,
    })?;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "inspect-640".to_owned(),
        asset_id,
        representation: "preview".to_owned(),
        lod: 640,
        geometry_revision: 0,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-640.rgba"),
        byte_size: 640,
        source_location_key: Some(location_key),
        source_file_id_key: file_id_key,
        source_byte_size: Some(byte_size),
        source_modified_at_ms: Some(modified_at_ms),
        last_accessed_at: 4,
        created_at: 2,
    })?;
    assert_eq!(
        store.current_preview_relative_path(asset_id, location_key, 640)?,
        Some(PathBuf::from(
            "ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-640.rgba"
        ))
    );
    assert_eq!(
        store.current_preview_relative_path(asset_id, location_key, 160)?,
        Some(PathBuf::from(
            "ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba"
        ))
    );
    Ok(())
}

#[test]
fn browse_search_and_preview_resolution_refuse_decoder_revision_one() -> Result<(), Box<dyn std::error::Error>>
{
    let mut store = CatalogStore::open_in_memory(true)?;
    let root_id = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root_id,
        path: test_absolute_root("decoder"),
        volume_id: None,
        created_at: 1,
    })?;
    let asset_id = Uuid::new_v4();
    add_searchable_asset(&mut store, root_id, asset_id, "coast.jpg", "bretagne")?;
    let location_id: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
        [asset_id],
        |row| row.get(0),
    )?;
    let (file_id_blob, byte_size, modified_at): (Option<Vec<u8>>, i64, i64) = store.connection.query_row(
        "SELECT file_id_key, byte_size, modified_at FROM asset_locations WHERE location_id = ?1",
        [location_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let source_file_id_key = file_id_blob
        .as_deref()
        .map(atlas_native_file_id::NativeFileIdKey::try_from_blob)
        .transpose()?;
    let stale = PathBuf::from("ab/cd/deadbeef/g0002/decoder-1/srgb/thumbnail/lod-160.rgba");
    let current = PathBuf::from("ab/cd/deadbeef/g0002/decoder-2/srgb/thumbnail/lod-160.rgba");
    let source_byte_size = u64::try_from(byte_size)?;
    let entry = |cache_key: &str, relative_path: &Path, created_at: i64| CacheEntryRecord {
        cache_key: cache_key.to_owned(),
        asset_id,
        representation: "preview".to_owned(),
        lod: 160,
        geometry_revision: 2,
        color_space: "srgb".to_owned(),
        relative_path: relative_path.to_path_buf(),
        byte_size: 160,
        source_location_key: Some(location_id),
        source_file_id_key: source_file_id_key.clone(),
        source_byte_size: Some(source_byte_size),
        source_modified_at_ms: Some(modified_at),
        last_accessed_at: created_at,
        created_at,
    };
    store.upsert_cache_entry(&entry("stale-decoder", &stale, 1))?;
    assert!(
        store.list_browse_assets(root_id, 0, 10)?.assets[0]
            .preview_cache_path
            .is_none()
    );
    assert!(
        store
            .current_preview_relative_path(asset_id, location_id, 640)?
            .is_none()
    );
    assert!(
        store
            .cache_entry_path(asset_id, location_id, "preview", 160, 2)?
            .is_none()
    );
    assert!(
        store.search_browse_assets(root_id, "bretagne", 0, 10)?.assets[0]
            .asset
            .preview_cache_path
            .is_none()
    );
    assert!(store.cache_entry_is_current(asset_id, location_id, "preview", &stale)?);
    assert_eq!(
        store.list_cache_entries_lru("preview")?[0].cache_key,
        "stale-decoder"
    );

    store.upsert_cache_entry(&entry("current-decoder", &current, 2))?;
    let exposed = current.to_string_lossy().into_owned();
    assert_eq!(
        store.list_browse_assets(root_id, 0, 10)?.assets[0]
            .preview_cache_path
            .as_deref(),
        Some(exposed.as_str())
    );
    assert_eq!(
        store.current_preview_relative_path(asset_id, location_id, 160)?,
        Some(current.clone())
    );
    assert_eq!(
        store.cache_entry_path(asset_id, location_id, "preview", 160, 2)?,
        Some(current)
    );
    assert_eq!(
        store.search_browse_assets(root_id, "bretagne", 0, 10)?.assets[0]
            .asset
            .preview_cache_path
            .as_deref(),
        Some(exposed.as_str())
    );
    let retained = store
        .list_cache_entries_lru("preview")?
        .into_iter()
        .map(|record| record.cache_key)
        .collect::<Vec<_>>();
    assert_eq!(
        retained,
        vec!["stale-decoder".to_owned(), "current-decoder".to_owned()]
    );
    Ok(())
}

#[test]
fn staged_batches_do_not_expose_locations_before_reconciliation() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(12, 8, Rgba([10_u8, 20, 30, 255]));
    for index in 0..3 {
        image.save_with_format(
            directory.path().join(format!("image-{index}.png")),
            ImageFormat::Png,
        )?;
    }
    let mut initial_report = scan_root(directory.path(), ScanOptions::default())?;
    initial_report.started_at_ms = 0;
    let root_id = initial_report.root_id;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&initial_report)?;
    assert_eq!(store.list_browse_assets(root_id, 0, 20)?.total, 3);

    let unrelated_directory = tempfile::tempdir()?;
    image.save_with_format(unrelated_directory.path().join("unrelated.png"), ImageFormat::Png)?;
    let mut unrelated_report = scan_root(unrelated_directory.path(), ScanOptions::default())?;
    unrelated_report.started_at_ms = 1;
    unrelated_report.completed_at_ms = 2;
    let unrelated_asset_id = unrelated_report.assets[0].asset_id;
    store.apply_scan_report(&unrelated_report)?;

    std::fs::remove_file(directory.path().join("image-0.png"))?;
    image.save_with_format(directory.path().join("00-new.png"), ImageFormat::Png)?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 100, 1_000)?;
    let first_batch = session.next_batch(1).ok_or("expected one scan batch")?;
    assert_eq!(first_batch.assets[0].relative_path, "00-new.png");
    assert_eq!(store.apply_scan_batch_at(&first_batch, 101, 1_001)?, 1);

    let visible_mid_scan = store.list_browse_assets(root_id, 0, 20)?;
    assert_eq!(visible_mid_scan.total, 3);
    assert!(
        visible_mid_scan
            .assets
            .iter()
            .all(|asset| asset.relative_path != "00-new.png")
    );
    while let Some(batch) = session.next_batch(1) {
        store.apply_scan_batch_at(&batch, 102, 1_002)?;
    }
    let completion = session.finish()?;
    let summary = store.complete_scan_at(&completion, 103)?;
    assert_eq!(summary.removed_location_count, 1);
    let reconciled = store.list_browse_assets(root_id, 0, 20)?;
    assert_eq!(reconciled.total, 3);
    assert!(
        reconciled
            .assets
            .iter()
            .any(|asset| asset.relative_path == "00-new.png")
    );
    assert!(
        reconciled
            .assets
            .iter()
            .all(|asset| asset.relative_path != "image-0.png")
    );
    let unrelated_updated_at: i64 = store.connection.query_row(
        "SELECT updated_at FROM assets WHERE id = ?1",
        [unrelated_asset_id],
        |row| row.get(0),
    )?;
    assert_eq!(unrelated_updated_at, 2);
    Ok(())
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "the regression intentionally proves the complete batch lifecycle: staging, replay, conflict, cancellation, and takeover"
)]
fn scan_batches_stage_presence_idempotently_without_mutating_catalogue()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(12, 8, Rgba([10_u8, 20, 30, 255]));
    image.save_with_format(directory.path().join("existing.png"), ImageFormat::Png)?;
    let initial = scan_root(directory.path(), ScanOptions::default())?;
    let root_id = initial.root_id;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&initial)?;
    let before = (
        store.asset_count()?,
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                row.get::<_, i64>(0)
            })?,
    );

    image.save_with_format(directory.path().join("decoded.png"), ImageFormat::Png)?;
    std::fs::write(directory.path().join("decode-red.png"), b"not a PNG")?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 10, 100)?;
    let batch = session.next_batch(256).ok_or("expected staged batch")?;
    assert_eq!(batch.observed_path_keys.len(), 3);
    assert_eq!(batch.assets.len(), 2);
    assert_eq!(store.apply_scan_batch_at(&batch, 20, 110)?, 3);
    let after_first_stage = (
        store.asset_count()?,
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        store
            .connection
            .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                row.get::<_, i64>(0)
            })?,
    );
    assert_eq!(after_first_stage, before);
    let decode_red: (Option<String>, Option<i64>, Option<i64>) = store.connection.query_row(
        "SELECT media_type, width, height FROM scan_observations
         WHERE root_id = ?1 AND scan_id = ?2 AND relative_path_display = 'decode-red.png'",
        params![root_id, batch.progress.scan_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(decode_red, (None, None, None));
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![root_id, batch.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        3
    );

    assert_eq!(store.apply_scan_batch_at(&batch, 21, 120)?, 3);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![root_id, batch.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        3
    );
    let mut conflicting = batch.clone();
    let decoded_index = conflicting
        .assets
        .iter()
        .position(|asset| asset.relative_path == "decoded.png")
        .ok_or("missing decoded observation")?;
    let decoded_key = conflicting.assets[decoded_index].relative_path_key.clone();
    conflicting.assets[decoded_index].byte_size =
        conflicting.assets[decoded_index].byte_size.saturating_add(1);
    let observed_index = conflicting
        .observed_path_keys
        .iter()
        .position(|observation| observation.relative_path_key == decoded_key)
        .ok_or("missing matching native observation")?;
    conflicting.observed_path_keys[observed_index].byte_size = conflicting.observed_path_keys[observed_index]
        .byte_size
        .saturating_add(1);
    assert!(matches!(
        store.apply_scan_batch_at(&conflicting, 22, 130),
        Err(CatalogError::ConflictingScanObservation { scan_id }) if scan_id == batch.progress.scan_id
    ));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        3
    );
    assert_eq!(
        (
            store.asset_count()?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                    row.get::<_, i64>(0)
                })?,
        ),
        before
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;

    assert!(store.cancel_scan(root_id, batch.progress.scan_id)?);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        0
    );
    let mut retry = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&retry.progress(), 30, 100)?;
    let retry_batch = retry.next_batch(256).ok_or("expected retry batch")?;
    store.apply_scan_batch_at(&retry_batch, 40, 110)?;
    let takeover = ScanSession::start(directory.path(), ScanOptions::default())?;
    let claim = store.begin_scan_at(&takeover.progress(), 110, 210)?;
    assert_eq!(claim.recovered_scan_id, Some(retry_batch.progress.scan_id));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        0
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn staging_constraint_and_conflict_failures_roll_back_progress_and_rows()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
    image.save_with_format(directory.path().join("first.png"), ImageFormat::Png)?;
    image.save_with_format(directory.path().join("second.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let mut invalid_session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&invalid_session.progress(), 10, 100)?;
    let mut invalid_batch = invalid_session.next_batch(256).ok_or("expected invalid batch")?;
    invalid_batch.assets[0].width = 0;
    assert!(matches!(
        store.apply_scan_batch_at(&invalid_batch, 20, 110),
        Err(CatalogError::Sqlite(error))
            if matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation)
            )
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT lease_expires_at, processed_count, discovered_count FROM active_root_scans
             WHERE root_id = ?1",
            [invalid_batch.progress.root_id],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?
            )),
        )?,
        (100, 0, 0)
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        0
    );
    assert!(store.cancel_scan(invalid_batch.progress.root_id, invalid_batch.progress.scan_id)?);

    let mut conflict_session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&conflict_session.progress(), 30, 120)?;
    let conflict_batch = conflict_session
        .next_batch(256)
        .ok_or("expected conflict batch")?;
    let existing = conflict_batch
        .observed_path_keys
        .last()
        .ok_or("expected second observation")?;
    store.connection.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
           byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds,
           media_type, width, height
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'image/png', 8, 8)",
        params![
            conflict_batch.progress.root_id,
            conflict_batch.progress.scan_id,
            existing.relative_path_key.as_blob(),
            existing.relative_path_display,
            existing
                .file_id_key
                .as_ref()
                .map(atlas_native_file_id::NativeFileIdKey::as_blob),
            i64::try_from(existing.byte_size)?,
            existing.modified_at_ms,
            existing.modified_at_seconds,
            i64::from(if existing.modified_at_nanoseconds == 999_999_999 {
                999_999_998
            } else {
                existing.modified_at_nanoseconds + 1
            }),
        ],
    )?;
    assert!(matches!(
        store.apply_scan_batch_at(&conflict_batch, 40, 130),
        Err(CatalogError::ConflictingScanObservation { scan_id }) if scan_id == conflict_batch.progress.scan_id
    ));
    // The first pending row was only in the temp table, so a conflict on the second durable
    // row cannot partially persist it or the lease/progress refresh.
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT lease_expires_at, processed_count, discovered_count FROM active_root_scans
             WHERE root_id = ?1",
            [conflict_batch.progress.root_id],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?
            )),
        )?,
        (120, 0, 0)
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn completion_reconciles_complete_and_empty_snapshots() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
    image.save_with_format(directory.path().join("keep.png"), ImageFormat::Png)?;
    let initial = scan_root(directory.path(), ScanOptions::default())?;
    let root_id = initial.root_id;
    let mut store = CatalogStore::open_in_memory(false)?;
    store.apply_scan_report(&initial)?;
    std::fs::remove_file(directory.path().join("keep.png"))?;
    image.save_with_format(directory.path().join("unapplied.png"), ImageFormat::Png)?;
    let mut unapplied = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&unapplied.progress(), 10, 100)?;
    while let Some(batch) = unapplied.next_batch(256) {
        store.apply_scan_batch_at(&batch, 15, 105)?;
    }
    let completion = unapplied.finish()?;
    store.complete_scan_at(&completion, 20)?;
    assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 1);

    let empty_directory = tempfile::tempdir()?;
    let empty = ScanSession::start(empty_directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&empty.progress(), 30, 120)?;
    let empty_completion = empty.finish()?;
    store.complete_scan_at(&empty_completion, 40)?;
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn staged_completion_persists_exact_nanos_and_only_safe_owner_publishes_generation()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs::FileTimes;
    use std::time::{Duration, UNIX_EPOCH};

    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("exact.png");
    ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255])).save_with_format(&image_path, ImageFormat::Png)?;
    let set_modified = |nanoseconds| -> Result<(), Box<dyn std::error::Error>> {
        let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
        file.set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, nanoseconds)),
        )?;
        Ok(())
    };
    set_modified(123_456_789)?;

    let mut store = CatalogStore::open_in_memory(false)?;
    let mut first = ScanSession::start(directory.path(), ScanOptions::default())?;
    let root_id = first.progress().root_id;
    store.begin_scan_at(&first.progress(), 10, 100)?;
    let first_batch = first.next_batch(256).ok_or("expected first exact batch")?;
    let first_observation = first_batch
        .observed_path_keys
        .first()
        .ok_or("expected first exact observation")?
        .clone();
    assert_ne!(first_observation.modified_at_nanoseconds % 1_000_000, 0);
    store.apply_scan_batch_at(&first_batch, 11, 101)?;
    let first_completion = first.finish()?;
    store.complete_scan_at(&first_completion, 12)?;
    assert_eq!(
        store.connection.query_row(
            "SELECT modified_at_seconds, modified_at_nanoseconds
             FROM asset_locations WHERE root_id = ?1",
            [root_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
        )?,
        (
            first_observation.modified_at_seconds,
            first_observation.modified_at_nanoseconds
        )
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        Some(first_completion.progress.scan_id)
    );

    set_modified(987_654_321)?;
    let mut second = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&second.progress(), 20, 110)?;
    let second_batch = second.next_batch(256).ok_or("expected rescan batch")?;
    let second_observation = second_batch
        .observed_path_keys
        .first()
        .ok_or("expected rescan observation")?
        .clone();
    assert_ne!(
        first_observation.modified_at_nanoseconds,
        second_observation.modified_at_nanoseconds
    );
    store.apply_scan_batch_at(&second_batch, 21, 111)?;
    let second_completion = second.finish()?;
    store.complete_scan_at(&second_completion, 22)?;
    assert_eq!(
        store.connection.query_row(
            "SELECT modified_at_seconds, modified_at_nanoseconds
             FROM asset_locations WHERE root_id = ?1",
            [root_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
        )?,
        (
            second_observation.modified_at_seconds,
            second_observation.modified_at_nanoseconds
        )
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        Some(second_completion.progress.scan_id)
    );

    let mut stale = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&stale.progress(), 30, 120)?;
    let stale_batch = stale.next_batch(256).ok_or("expected stale batch")?;
    store.apply_scan_batch_at(&stale_batch, 31, 121)?;
    let stale_completion = stale.finish()?;
    let replacement = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&replacement.progress(), 121, 220)?;
    assert!(matches!(
        store.complete_scan_at(&stale_completion, 122),
        Err(CatalogError::ScanLeaseLost { scan_id, .. }) if scan_id == stale_completion.progress.scan_id
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        Some(second_completion.progress.scan_id)
    );
    assert!(store.cancel_scan(root_id, replacement.progress().scan_id)?);
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        Some(second_completion.progress.scan_id)
    );

    let mut unsafe_scan = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&unsafe_scan.progress(), 130, 230)?;
    let unsafe_batch = unsafe_scan.next_batch(256).ok_or("expected unsafe batch")?;
    store.apply_scan_batch_at(&unsafe_batch, 131, 231)?;
    let mut unsafe_completion = unsafe_scan.finish()?;
    unsafe_completion.reconciliation_safe = false;
    store.complete_scan_at(&unsafe_completion, 132)?;
    assert_eq!(
        store.connection.query_row(
            "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, Option<Uuid>>(0),
        )?,
        None
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn failed_completion_rolls_back_generation_and_exact_location_fingerprint()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs::FileTimes;
    use std::time::{Duration, UNIX_EPOCH};

    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image_path = directory.path().join("rollback.png");
    ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255])).save_with_format(&image_path, ImageFormat::Png)?;
    let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
    file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, 111_222_333)))?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let root_id = first.progress.root_id;
    let before: (i64, i64, Option<Uuid>) = store.connection.query_row(
        "SELECT locations.modified_at_seconds, locations.modified_at_nanoseconds,
                state.last_completed_scan_id
         FROM asset_locations AS locations
         JOIN root_scan_state AS state ON state.root_id = locations.root_id
         WHERE locations.root_id = ?1",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(before.2, Some(first.progress.scan_id));

    let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
    file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_001, 777_888_999)))?;
    let mut failed = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&failed.progress(), 20, 120)?;
    let batch = failed.next_batch(256).ok_or("expected rollback batch")?;
    store.apply_scan_batch_at(&batch, 21, 121)?;
    let completion = failed.finish()?;
    store.connection.execute_batch(
        "CREATE TRIGGER fail_scan_completion
         BEFORE DELETE ON active_root_scans
         BEGIN
           SELECT RAISE(ABORT, 'injected scan completion failure');
         END;",
    )?;
    assert!(store.complete_scan_at(&completion, 22).is_err());
    let after: (i64, i64, Option<Uuid>) = store.connection.query_row(
        "SELECT locations.modified_at_seconds, locations.modified_at_nanoseconds,
                state.last_completed_scan_id
         FROM asset_locations AS locations
         JOIN root_scan_state AS state ON state.root_id = locations.root_id
         WHERE locations.root_id = ?1",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(after, before);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    store.quick_check()?;
    Ok(())
}

#[test]
fn staged_batch_cursor_is_contiguous_and_replay_never_regresses_progress()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
    image.save_with_format(directory.path().join("first.png"), ImageFormat::Png)?;
    image.save_with_format(directory.path().join("second.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 10, 100)?;
    let first = session.next_batch(1).ok_or("expected first batch")?;
    assert_eq!(first.start_processed_count, 0);
    store.apply_scan_batch_at(&first, 20, 110)?;
    assert_eq!(store.apply_scan_batch_at(&first, 21, 120)?, 1);
    let second = session.next_batch(1).ok_or("expected second batch")?;
    assert_eq!(second.start_processed_count, 1);
    let mut gap = second.clone();
    gap.start_processed_count = 2;
    assert!(matches!(
        store.apply_scan_batch_at(&gap, 22, 130),
        Err(CatalogError::ScanBatchGap { scan_id }) if scan_id == second.progress.scan_id
    ));
    let mut changed_total = second.clone();
    changed_total.progress.total_count = changed_total.progress.total_count.saturating_add(1);
    assert!(matches!(
        store.apply_scan_batch_at(&changed_total, 22, 130),
        Err(CatalogError::ScanBatchProgressConflict { scan_id }) if scan_id == second.progress.scan_id
    ));
    assert_eq!(
        store.connection.query_row(
            "SELECT processed_count, total_count FROM active_root_scans WHERE root_id = ?1",
            [second.progress.root_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?,
        (1, 2)
    );
    store.apply_scan_batch_at(&second, 23, 130)?;
    assert_eq!(
        store.connection.query_row(
            "SELECT processed_count, total_count FROM active_root_scans WHERE root_id = ?1",
            [second.progress.root_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?,
        (2, 2)
    );
    Ok(())
}

#[test]
fn abandoned_scan_lease_fences_old_owner_and_allows_takeover_retry() -> Result<(), Box<dyn std::error::Error>>
{
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
        .save_with_format(directory.path().join("image.png"), ImageFormat::Png)?;
    let first_id = Uuid::new_v4();
    let second_id = Uuid::new_v4();
    let mut first = ScanSession::start_with_id(directory.path(), ScanOptions::default(), first_id)?;
    let mut second = ScanSession::start_with_id(directory.path(), ScanOptions::default(), second_id)?;
    let mut store = CatalogStore::open_in_memory(true)?;

    store.begin_scan_at(&first.progress(), 10, 100)?;
    store.heartbeat_scan_at(first.progress().root_id, first_id, 50, 150)?;
    let stale_batch = first.next_batch(256).ok_or("expected stale batch")?;
    store.apply_scan_batch_at(&stale_batch, 40, 120)?;
    let heartbeat_expiry: i64 = store.connection.query_row(
        "SELECT lease_expires_at FROM active_root_scans WHERE root_id = ?1",
        [first.progress().root_id],
        |row| row.get(0),
    )?;
    assert_eq!(heartbeat_expiry, 150);
    assert!(matches!(
        store.begin_scan_at(&second.progress(), 149, 250),
        Err(CatalogError::ScanAlreadyRunning { scan_id, .. }) if scan_id == first_id
    ));
    assert!(matches!(
        store.apply_scan_batch_at(&stale_batch, 150, 300),
        Err(CatalogError::ScanLeaseLost { scan_id, .. }) if scan_id == first_id
    ));
    assert!(matches!(
        store.heartbeat_scan_at(second.progress().root_id, first_id, 150, 300),
        Err(CatalogError::ScanLeaseLost { scan_id, .. }) if scan_id == first_id
    ));
    let recovered = store.begin_scan_at(&second.progress(), 150, 250)?;
    assert_eq!(recovered.recovered_scan_id, Some(first_id));

    assert!(!store.cancel_scan(first.progress().root_id, first_id)?);

    assert!(matches!(
        store.apply_scan_batch_at(&stale_batch, 151, 300),
        Err(CatalogError::ScanLeaseLost { scan_id, .. }) if scan_id == first_id
    ));
    let retry_batch = second.next_batch(256).ok_or("expected takeover retry batch")?;
    assert_eq!(store.apply_scan_batch_at(&retry_batch, 151, 300)?, 1);
    let completion = second.finish()?;
    store.complete_scan_at(&completion, 152)?;
    assert!(!store.cancel_scan(retry_batch.progress.root_id, second_id)?);
    Ok(())
}

#[test]
fn live_scan_lease_uses_database_time_for_heartbeat_batches_and_completion()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
        .save_with_format(directory.path().join("image.png"), ImageFormat::Png)?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    assert!(matches!(
        store.begin_scan(&session.progress(), 0),
        Err(CatalogError::InvalidScanLease)
    ));
    store.begin_scan(&session.progress(), 30_000)?;
    store.heartbeat_scan(session.progress().root_id, session.progress().scan_id, 30_000)?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch(&batch, 30_000)?;
    }
    let completion = session.finish()?;
    store.complete_scan(&completion)?;
    assert!(!store.cancel_scan(completion.progress.root_id, completion.progress.scan_id)?);

    let expired = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan(&expired.progress(), 30_000)?;
    store.connection.execute(
        "UPDATE active_root_scans
         SET lease_expires_at = CAST(unixepoch('subsec') * 1000 AS INTEGER) - 1
         WHERE root_id = ?1 AND scan_id = ?2",
        params![expired.progress().root_id, expired.progress().scan_id],
    )?;
    assert!(matches!(
        store.heartbeat_scan(expired.progress().root_id, expired.progress().scan_id, 30_000),
        Err(CatalogError::ScanLeaseLost { .. })
    ));
    Ok(())
}

#[test]
fn heartbeat_never_revives_a_lease_expired_by_a_contending_writer() -> Result<(), Box<dyn std::error::Error>>
{
    use atlas_library_scanner::{ScanOptions, ScanSession};

    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let config = CatalogStoreConfig::local_default(database_path);
    let mut owner = CatalogStore::open(&config)?;
    let mut heartbeat = CatalogStore::open(&config)?;
    let directory = tempfile::tempdir()?;
    let session = ScanSession::start(directory.path(), ScanOptions::default())?;
    let root_id = session.progress().root_id;
    let scan_id = session.progress().scan_id;
    owner.begin_scan(&session.progress(), 30_000)?;

    let blocking = owner
        .connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    blocking.execute(
        "UPDATE active_root_scans
         SET lease_expires_at = CAST(unixepoch('subsec') * 1000 AS INTEGER) - 1
         WHERE root_id = ?1 AND scan_id = ?2",
        params![root_id, scan_id],
    )?;
    let (started_sender, started_receiver) = std::sync::mpsc::sync_channel(1);
    let renewal = std::thread::spawn(move || {
        assert!(started_sender.send(()).is_ok());
        heartbeat.heartbeat_scan(root_id, scan_id, 30_000)
    });
    started_receiver.recv()?;
    blocking.commit()?;

    assert!(matches!(
        renewal.join().map_err(|_| "heartbeat thread panicked")?,
        Err(CatalogError::ScanLeaseLost { .. })
    ));
    let (expiry, current): (i64, i64) = owner.connection.query_row(
        "SELECT lease_expires_at, CAST(unixepoch('subsec') * 1000 AS INTEGER)
         FROM active_root_scans WHERE root_id = ?1",
        [root_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert!(expiry < current);
    Ok(())
}

#[test]
fn cancelled_scan_keeps_unseen_locations_until_a_full_retry() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
    image.save_with_format(directory.path().join("keep.png"), ImageFormat::Png)?;
    image.save_with_format(directory.path().join("remove.png"), ImageFormat::Png)?;
    let mut initial = scan_root(directory.path(), ScanOptions::default())?;
    initial.started_at_ms = 1;
    initial.completed_at_ms = 2;
    let root_id = initial.root_id;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&initial)?;

    std::fs::remove_file(directory.path().join("remove.png"))?;
    let mut cancelled = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&cancelled.progress(), 10, 100)?;
    let batch = cancelled.next_batch(256).ok_or("expected cancellation batch")?;
    store.apply_scan_batch_at(&batch, 20, 110)?;
    assert!(store.cancel_scan(root_id, cancelled.progress().scan_id)?);
    assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 2);

    let mut retry = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&retry.progress(), 120, 220)?;
    while let Some(retry_batch) = retry.next_batch(256) {
        store.apply_scan_batch_at(&retry_batch, 130, 230)?;
    }
    let completion = retry.finish()?;
    store.complete_scan_at(&completion, 140)?;
    assert!(!store.cancel_scan(root_id, completion.progress.scan_id)?);
    assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 1);
    Ok(())
}

#[test]
fn scan_identity_preserves_observed_decode_failures_and_reconciles_same_timestamp()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([4_u8, 5, 6, 255]));
    image.save_with_format(directory.path().join("present.png"), ImageFormat::Png)?;
    image.save_with_format(directory.path().join("removed.png"), ImageFormat::Png)?;
    let mut initial = scan_root(directory.path(), ScanOptions::default())?;
    initial.started_at_ms = 42;
    initial.completed_at_ms = 43;
    let root_id = initial.root_id;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&initial)?;

    std::fs::write(directory.path().join("present.png"), b"not a decodable png")?;
    std::fs::remove_file(directory.path().join("removed.png"))?;
    let mut retry = scan_root(directory.path(), ScanOptions::default())?;
    retry.started_at_ms = 42;
    retry.completed_at_ms = 44;
    let summary = store.apply_scan_report(&retry)?;

    assert_eq!(retry.discovered_count, 0);
    assert_eq!(retry.observed_paths, ["present.png"]);
    assert_eq!(summary.removed_location_count, 1);
    let page = store.list_browse_assets(root_id, 0, 10)?;
    assert_eq!(page.total, 1);
    assert_eq!(page.assets[0].relative_path, "present.png");
    Ok(())
}

#[test]
fn catalog_open_file_lock_is_exclusive() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let database_path = directory.path().join("catalog.sqlite3");
    let held = acquire_catalog_open_lock(&database_path)?;
    let contended = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(catalog_open_lock_path(&database_path))?;
    assert!(FileExt::try_lock_exclusive(&contended).is_err());
    drop(held);
    FileExt::lock_exclusive(&contended)?;
    Ok(())
}

#[test]
fn concurrent_database_open_serializes_migrations() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{Arc, Barrier};

    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let worker_config = config.clone();
        let worker_barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            worker_barrier.wait();
            CatalogStore::open(&worker_config)
                .map(|_| ())
                .map_err(|error| error.to_string())
        }));
    }
    for handle in handles {
        handle.join().map_err(|_| "catalog migration worker panicked")??;
    }
    let store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    Ok(())
}

#[test]
fn migrated_wal_catalog_opens_while_another_connection_is_writing() -> Result<(), Box<dyn std::error::Error>>
{
    use std::sync::mpsc;

    let directory = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
    let mut writer = CatalogStore::open(&config)?;
    let transaction = writer
        .connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let opener_config = config;
    let (sender, receiver) = mpsc::channel();
    let (started_sender, started_receiver) = mpsc::channel();
    let opener = std::thread::spawn(move || {
        let _ = started_sender.send(());
        let result = CatalogStore::open(&opener_config).map(|_| ());
        let _ = sender.send(result);
    });

    started_receiver
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "catalog opener thread did not start")?;
    let opened_while_writing = receiver.recv_timeout(Duration::from_millis(500));
    drop(transaction);
    opener.join().map_err(|_| "catalog opener panicked")?;
    let opened_while_writing =
        opened_while_writing.map_err(|_| "a migrated WAL catalog blocked behind an unrelated writer")?;
    opened_while_writing?;
    Ok(())
}

#[test]
fn truncated_snapshot_never_reconciles_unseen_locations() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, scan_root};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let image = ImageBuffer::from_pixel(8, 8, Rgba([7_u8, 8, 9, 255]));
    image.save_with_format(directory.path().join("first.png"), ImageFormat::Png)?;
    image.save_with_format(directory.path().join("second.png"), ImageFormat::Png)?;
    let initial = scan_root(directory.path(), ScanOptions::default())?;
    let root_id = initial.root_id;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.apply_scan_report(&initial)?;

    let partial = scan_root(
        directory.path(),
        ScanOptions {
            max_entries: Some(1),
            ..ScanOptions::default()
        },
    )?;
    assert!(!partial.reconciliation_safe);
    let summary = store.apply_scan_report(&partial)?;
    assert_eq!(summary.removed_location_count, 0);
    assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 2);
    Ok(())
}

#[test]
fn classification_batch_is_atomic() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let first_id = Uuid::new_v4();
    let second_id = Uuid::new_v4();
    let missing_id = Uuid::new_v4();
    let mut first = test_asset(first_id);
    first.content_hash = None;
    let mut second = test_asset(second_id);
    second.content_hash = None;
    store.upsert_asset(&first)?;
    store.upsert_asset(&second)?;

    let failed = store.update_asset_classifications(
        &[
            AssetClassificationUpdate {
                asset_id: first_id,
                rating: 1,
                favorite: false,
                label: None,
            },
            AssetClassificationUpdate {
                asset_id: missing_id,
                rating: 2,
                favorite: false,
                label: Some("blue".to_owned()),
            },
        ],
        100,
    );
    assert!(matches!(failed, Err(CatalogError::AssetNotFound(id)) if id == missing_id));
    let unchanged: (u8, bool, Option<String>) = store.connection.query_row(
        "SELECT rating, favorite, label FROM assets WHERE id = ?1",
        [first_id],
        |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0, row.get(2)?)),
    )?;
    assert_eq!(unchanged, (4, true, Some("yellow".to_owned())));

    let count = store.update_asset_classifications(
        &[
            AssetClassificationUpdate {
                asset_id: first_id,
                rating: 5,
                favorite: true,
                label: Some("red".to_owned()),
            },
            AssetClassificationUpdate {
                asset_id: second_id,
                rating: 3,
                favorite: false,
                label: None,
            },
        ],
        110,
    )?;
    assert_eq!(count, 2);
    Ok(())
}

#[test]
fn rotation_batch_is_atomic_and_preserves_order() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let first_id = Uuid::new_v4();
    let second_id = Uuid::new_v4();
    let missing_id = Uuid::new_v4();
    let mut first = test_asset(first_id);
    first.content_hash = None;
    first.geometry_revision = 0;
    let mut second = test_asset(second_id);
    second.content_hash = None;
    second.geometry_revision = 0;
    store.upsert_asset(&first)?;
    store.upsert_asset(&second)?;

    let failed = store.rotate_assets(&[first_id, missing_id], true, 200);
    assert!(matches!(failed, Err(CatalogError::AssetNotFound(id)) if id == missing_id));
    assert_eq!(store.geometry_edit(first_id)?, None);

    let rotated = store.rotate_assets(&[second_id, first_id], false, 210)?;
    assert_eq!(rotated.len(), 2);
    assert_eq!(rotated[0].0, second_id);
    assert_eq!(rotated[1].0, first_id);
    assert_eq!(rotated[0].1.quarter_turns, 3);
    assert_eq!(rotated[1].1.quarter_turns, 3);
    Ok(())
}

#[test]
fn rejects_invalid_rating() -> Result<(), CatalogError> {
    let store = CatalogStore::open_in_memory(false)?;
    let mut asset = test_asset(Uuid::new_v4());
    asset.content_hash = None;
    asset.rating = 6;

    let result = store.upsert_asset(&asset);
    assert!(matches!(result, Err(CatalogError::InvalidRating(6))));
    Ok(())
}

#[test]
fn completion_preserves_search_metadata_after_the_last_location_disappears()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let nested = directory.path().join("nested");
    std::fs::create_dir(&nested)?;
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
        .save_with_format(nested.join("tagged.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
    store.replace_search_document(&SearchDocument {
        asset_id,
        file_name: "tagged.png".to_owned(),
        path: "nested/tagged.png".to_owned(),
        tags: "irreplaceable-tag".to_owned(),
        metadata: "user-note".to_owned(),
    })?;

    std::fs::remove_file(nested.join("tagged.png"))?;
    let removed = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
    assert_eq!(removed.progress.total_count, 0);
    assert_eq!(store.search_asset_ids("irreplaceable", 10)?, [asset_id]);
    assert_eq!(
        store.connection.query_row(
            "SELECT file_name, path, tags, metadata FROM asset_search WHERE asset_id = ?1",
            [asset_id.to_string()],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?
            )),
        )?,
        (
            "tagged.png".to_owned(),
            "nested/tagged.png".to_owned(),
            "irreplaceable-tag".to_owned(),
            "user-note".to_owned(),
        )
    );
    assert_eq!(
        store
            .connection
            .query_row("SELECT missing FROM assets WHERE id = ?1", [asset_id], |row| row
                .get::<_, i64>(
                0
            ))?,
        1
    );
    Ok(())
}

#[test]
fn unchanged_completion_avoids_timestamp_only_catalogue_writes() -> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
        .save_with_format(directory.path().join("warm.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
    let before: (i64, i64) = store.connection.query_row(
        "SELECT a.updated_at, l.last_seen_at
         FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id WHERE a.id = ?1",
        [asset_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    reconcile_directory_snapshot(&mut store, directory.path(), 1_000)?;
    let after: (i64, i64) = store.connection.query_row(
        "SELECT a.updated_at, l.last_seen_at
         FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id WHERE a.id = ?1",
        [asset_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(after, before);
    Ok(())
}

#[test]
fn native_rename_preserves_asset_location_edits_cache_and_search_tags()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let old_path = directory.path().join("old.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&old_path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
    let location_id: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
        [asset_id],
        |row| row.get(0),
    )?;
    let (source_file_id_blob, source_byte_size, source_modified_at_ms): (Option<Vec<u8>>, i64, i64) =
        store.connection.query_row(
            "SELECT file_id_key, byte_size, modified_at FROM asset_locations WHERE location_id = ?1",
            [location_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    let source_file_id_key = source_file_id_blob
        .as_deref()
        .map(atlas_native_file_id::NativeFileIdKey::try_from_blob)
        .transpose()?;
    store.update_asset_classification(asset_id, 5, true, Some("yellow"), 20)?;
    store.rotate_asset(asset_id, true, 21)?;
    store.upsert_cache_entry(&CacheEntryRecord {
        cache_key: "rename-preview".to_owned(),
        asset_id,
        representation: "preview".to_owned(),
        lod: 320,
        geometry_revision: 1,
        color_space: "srgb".to_owned(),
        relative_path: PathBuf::from("previews/rename.rgba"),
        byte_size: 64,
        source_location_key: Some(location_id),
        source_file_id_key,
        source_byte_size: Some(u64::try_from(source_byte_size)?),
        source_modified_at_ms: Some(source_modified_at_ms),
        last_accessed_at: 21,
        created_at: 21,
    })?;
    store.replace_search_document(&SearchDocument {
        asset_id,
        file_name: "old.png".to_owned(),
        path: "old.png".to_owned(),
        tags: "keep-this-tag".to_owned(),
        metadata: "keep-this-note".to_owned(),
    })?;

    std::fs::rename(&old_path, directory.path().join("folder-new.png"))?;
    reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
    let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
    assert_eq!(page.total, 1);
    assert_eq!(page.assets[0].asset_id, asset_id);
    assert_eq!(page.assets[0].relative_path, "folder-new.png");
    assert_eq!(page.assets[0].rating, 5);
    assert!(page.assets[0].favorite);
    assert_eq!(page.assets[0].quarter_turns, 1);
    assert_eq!(
        store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [asset_id],
            |row| row.get::<_, Uuid>(0),
        )?,
        location_id
    );
    assert!(store.cache_entry_is_current(
        asset_id,
        location_id,
        "preview",
        Path::new("previews/rename.rgba")
    )?);
    assert_eq!(store.search_asset_ids("keep", 10)?, [asset_id]);
    assert_eq!(
        store.connection.query_row(
            "SELECT file_name, path FROM asset_search WHERE asset_id = ?1",
            [asset_id.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?,
        ("folder-new.png".to_owned(), "folder-new.png".to_owned())
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn unsafe_completion_never_consumes_an_unobserved_location_as_a_rename()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::collections::HashSet;

    let directory = tempfile::tempdir()?;
    let original = directory.path().join("original.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&original, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;

    std::fs::rename(&original, directory.path().join("renamed.png"))?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 30, 130)?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, 31, 131)?;
    }
    let mut completion = session.finish()?;
    completion.reconciliation_safe = false;
    store.complete_scan_at(&completion, 32)?;

    let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
    assert_eq!(page.total, 2);
    assert!(page.assets.iter().all(|asset| asset.asset_id == asset_id));
    let paths = page
        .assets
        .iter()
        .map(|asset| asset.relative_path.as_str())
        .collect::<HashSet<_>>();
    assert_eq!(paths, HashSet::from(["original.png", "renamed.png"]));
    Ok(())
}

#[test]
fn replacement_at_the_same_path_allocates_new_asset_and_location_identities()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let archive = tempfile::tempdir()?;
    let path = directory.path().join("replace.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let old_asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
    let old_location_id: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
        [old_asset_id],
        |row| row.get(0),
    )?;
    store.update_asset_classification(old_asset_id, 5, true, Some("yellow"), 20)?;

    std::fs::rename(&path, archive.path().join("old-replace.png"))?;
    ImageBuffer::from_pixel(13, 11, Rgba([8_u8, 6, 4, 255])).save_with_format(&path, ImageFormat::Png)?;
    reconcile_directory_snapshot(&mut store, directory.path(), 30)?;

    let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
    assert_eq!(page.total, 1);
    let new_asset_id = page.assets[0].asset_id;
    assert_ne!(new_asset_id, old_asset_id);
    assert_eq!(
        (page.assets[0].width, page.assets[0].height),
        (Some(13), Some(11))
    );
    let new_location_id: Uuid = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
        [new_asset_id],
        |row| row.get(0),
    )?;
    assert_ne!(new_location_id, old_location_id);
    assert_eq!(
        store.connection.query_row(
            "SELECT missing, rating, favorite FROM assets WHERE id = ?1",
            [old_asset_id],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?
            )),
        )?,
        (1, 5, 1)
    );
    Ok(())
}

#[test]
fn disappeared_file_keeps_classification_and_returns_with_the_same_identity()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let archive = tempfile::tempdir()?;
    let path = directory.path().join("keep.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let root_id = first.progress.root_id;
    let page = store.list_browse_assets(root_id, 0, 10)?;
    let asset_id = page.assets[0].asset_id;
    let location_id = page.assets[0].location_key;
    store.update_asset_classification(asset_id, 5, true, Some("red"), 20)?;
    let edit = GeometryEdit::default().rotate_clockwise();
    store.save_geometry_edit(asset_id, &edit, 21)?;

    std::fs::rename(&path, archive.path().join("keep.png"))?;
    reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
    assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 0);
    assert_eq!(
        store.connection.query_row(
            "SELECT missing, rating, favorite, label FROM assets WHERE id = ?1",
            [asset_id],
            |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?
            )),
        )?,
        (1, 5, 1, Some("red".to_owned()))
    );
    assert_eq!(store.geometry_edit(asset_id)?, Some(edit.clone()));

    std::fs::rename(archive.path().join("keep.png"), &path)?;
    reconcile_directory_snapshot(&mut store, directory.path(), 50)?;
    let returned = store.list_browse_assets(root_id, 0, 10)?;
    assert_eq!(returned.total, 1);
    assert_eq!(returned.assets[0].asset_id, asset_id);
    assert_eq!(returned.assets[0].location_key, location_id);
    assert_eq!(returned.assets[0].rating, 5);
    assert!(returned.assets[0].favorite);
    assert_eq!(returned.assets[0].label.as_deref(), Some("red"));
    assert!(!returned.assets[0].missing);
    assert_eq!(returned.assets[0].quarter_turns, 1);
    assert_eq!(store.geometry_edit(asset_id)?, Some(edit));
    Ok(())
}

#[cfg(unix)]
#[test]
fn native_two_file_swap_preserves_the_identities_attached_to_each_file()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let first_path = directory.path().join("first.png");
    let second_path = directory.path().join("second.png");
    ImageBuffer::from_pixel(9, 7, Rgba([1_u8, 2, 3, 255])).save_with_format(&first_path, ImageFormat::Png)?;
    ImageBuffer::from_pixel(13, 11, Rgba([4_u8, 5, 6, 255]))
        .save_with_format(&second_path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let identities = {
        let mut statement = store.connection.prepare(
            "SELECT relative_path_display, asset_id, location_id
             FROM asset_locations WHERE root_id = ?1",
        )?;
        statement
            .query_map([initial.progress.root_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    (row.get::<_, Uuid>(1)?, row.get::<_, Uuid>(2)?),
                ))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?
    };
    let first_identity = identities
        .get("first.png")
        .copied()
        .ok_or("missing first identity")?;
    let second_identity = identities
        .get("second.png")
        .copied()
        .ok_or("missing second identity")?;

    let temporary_path = directory.path().join("swap.tmp");
    std::fs::rename(&first_path, &temporary_path)?;
    std::fs::rename(&second_path, &first_path)?;
    std::fs::rename(&temporary_path, &second_path)?;
    reconcile_directory_snapshot(&mut store, directory.path(), 30)?;

    let swapped = {
        let mut statement = store.connection.prepare(
            "SELECT relative_path_display, asset_id, location_id
             FROM asset_locations WHERE root_id = ?1",
        )?;
        statement
            .query_map([initial.progress.root_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    (row.get::<_, Uuid>(1)?, row.get::<_, Uuid>(2)?),
                ))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?
    };
    assert_eq!(swapped.get("first.png"), Some(&second_identity));
    assert_eq!(swapped.get("second.png"), Some(&first_identity));
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn decode_failure_preserves_existing_media_and_creates_a_presence_placeholder()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let existing_path = directory.path().join("existing.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
        .save_with_format(&existing_path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let existing_asset_id = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].asset_id;

    std::fs::write(&existing_path, b"corrupt but still present")?;
    std::fs::write(directory.path().join("new-corrupt.png"), b"also not decodable")?;
    let completion = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
    assert_eq!(completion.progress.discovered_count, 0);
    assert_eq!(completion.progress.issue_count, 2);

    let existing: (String, Option<i64>, Option<i64>, i64) = store.connection.query_row(
        "SELECT media_type, width, height, missing FROM assets WHERE id = ?1",
        [existing_asset_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(existing, ("image/png".to_owned(), Some(9), Some(7), 0));
    let placeholder: (String, Option<i64>, Option<i64>, i64) = store.connection.query_row(
        "SELECT a.media_type, a.width, a.height, a.missing
         FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id
         WHERE l.root_id = ?1 AND l.relative_path_display = 'new-corrupt.png'",
        [initial.progress.root_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(
        placeholder,
        ("application/octet-stream".to_owned(), None, None, 0)
    );
    assert_eq!(
        store.list_browse_assets(initial.progress.root_id, 0, 10)?.total,
        2
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn reconciliation_fault_after_key_release_rolls_back_catalogue_and_retains_staging()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let old_path = directory.path().join("before.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&old_path, ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].clone();

    std::fs::rename(&old_path, directory.path().join("after.png"))?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 30, 130)?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, 31, 131)?;
    }
    let completion = session.finish()?;
    store.connection.execute_batch(
        "CREATE TEMP TRIGGER fail_reconciliation_after_release
         BEFORE UPDATE OF relative_path_display ON asset_locations
         WHEN NEW.relative_path_display = 'after.png'
         BEGIN SELECT RAISE(ABORT, 'injected reconciliation fault'); END;",
    )?;
    assert!(matches!(
        store.complete_scan_at(&completion, 32),
        Err(CatalogError::Sqlite(_))
    ));
    store
        .connection
        .execute_batch("DROP TRIGGER fail_reconciliation_after_release")?;

    let after = store.list_browse_assets(initial.progress.root_id, 0, 10)?;
    assert_eq!(after.assets, [before]);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

#[test]
fn malformed_staged_native_key_fails_closed_and_retains_the_scan_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
        .save_with_format(directory.path().join("stable.png"), ImageFormat::Png)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?;

    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 30, 130)?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, 31, 131)?;
    }
    let completion = session.finish()?;
    store.connection.execute(
        "UPDATE scan_observations SET relative_path_key = X'01'
         WHERE root_id = ?1 AND scan_id = ?2",
        params![completion.progress.root_id, completion.progress.scan_id],
    )?;
    assert!(matches!(
        store.complete_scan_at(&completion, 32),
        Err(CatalogError::NativePath(_))
    ));
    assert_eq!(store.list_browse_assets(initial.progress.root_id, 0, 10)?, before);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn ambiguous_file_identity_rolls_back_completion_and_retains_staging()
-> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let first = directory.path().join("first.png");
    ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&first, ImageFormat::Png)?;
    std::fs::hard_link(&first, directory.path().join("second.png"))?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let original_asset = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].asset_id;
    let split_asset = Uuid::new_v4();
    let mut split_record = test_asset(split_asset);
    split_record.content_hash = None;
    store.upsert_asset(&split_record)?;
    store.connection.execute(
        "UPDATE asset_locations SET asset_id = ?1, asset_id_search = ?2
         WHERE root_id = ?3 AND relative_path_display = 'second.png'",
        params![split_asset, split_asset.to_string(), initial.progress.root_id],
    )?;
    let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?;

    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at(&session.progress(), 30, 130)?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, 31, 131)?;
    }
    let completion = session.finish()?;
    assert!(matches!(
        store.complete_scan_at(&completion, 32),
        Err(CatalogError::Reconciliation(
            ReconciliationError::AmbiguousReconciliation { .. }
        ))
    ));
    assert_eq!(store.list_browse_assets(initial.progress.root_id, 0, 10)?, before);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
            |row| row.get::<_, i64>(0),
        )?,
        2
    );
    assert!(
        store.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1)",
            [original_asset],
            |row| row.get::<_, i64>(0),
        )? != 0
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn completion_groups_new_hardlinks_under_one_asset() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let first = directory.path().join("first.png");
    ImageBuffer::from_pixel(7, 5, Rgba([2_u8, 4, 6, 255])).save_with_format(&first, ImageFormat::Png)?;
    std::fs::hard_link(&first, directory.path().join("second.png"))?;

    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    let mut store = CatalogStore::open_in_memory(true)?;
    store.begin_scan_at(&session.progress(), 10, 100)?;
    while let Some(batch) = session.next_batch(16) {
        store.apply_scan_batch_at(&batch, 20, 110)?;
    }
    let completion = session.finish()?;
    store.complete_scan_at(&completion, 30)?;

    let page = store.list_browse_assets(completion.progress.root_id, 0, 10)?;
    assert_eq!(page.total, 2);
    assert_eq!(page.assets[0].asset_id, page.assets[1].asset_id);
    let (assets, locations): (i64, i64) = store.connection.query_row(
        "SELECT (SELECT COUNT(*) FROM assets), (SELECT COUNT(*) FROM asset_locations)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!((assets, locations), (1, 2));
    assert!(foreign_key_check_is_clean(&store.connection)?);
    store.quick_check()?;
    Ok(())
}

fn file_type_descriptor(
    model: &str,
) -> Result<DetectorDescriptor, atlas_file_type_core::FileTypeContractError> {
    DetectorDescriptor::new("magika", "1.1.0", model, "high-confidence")
}

async fn detect_file_type_candidate(
    candidate: &super::FileTypeDetectionCandidate,
    descriptor: &DetectorDescriptor,
) -> Result<Box<atlas_file_type_core::DetectedFileType>, Box<dyn std::error::Error>> {
    let request_id = Uuid::new_v4();
    let request = FileTypeDetectionRequest::new(
        request_id,
        candidate.location_id(),
        candidate.absolute_path().clone(),
        candidate.fingerprint().clone(),
        candidate.claimed_extension().map(ToOwned::to_owned),
    )?;
    let response = FileTypeCandidate::new(
        "png",
        "image/png",
        "image",
        ConfidenceScore::from_parts(990_000)?,
        DetectionDecision::Trusted,
        ["png"],
    )?;
    let detector = FakeFileTypeDetector::scripted(
        descriptor.clone(),
        [(request_id, FakeDetectionResponse::detected(response))],
    );
    let runner =
        FileTypeDetectionRunner::new(FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)?);
    match runner
        .detect(&detector, &request, &DetectionCancellation::default())
        .await
    {
        FileTypeDetectionOutcome::Detected(result) => Ok(result),
        FileTypeDetectionOutcome::NotDetected(failure) => {
            Err(format!("unexpected redacted detection failure: {failure:?}").into())
        }
    }
}

#[test]
fn v14_file_type_cache_migration_is_additive_atomic_and_reopenable() -> Result<(), Box<dyn std::error::Error>>
{
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v13_catalog(&database_path)?;
    let faulty_migration = format!(
        "{}\nSELECT missing_column FROM file_type_detections;",
        include_str!("../migrations/0014_file_type_detection_cache.sql")
    );
    assert!(
        apply_migration(
            &mut connection,
            FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
            &faulty_migration,
        )
        .is_err()
    );
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'file_type_detections'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    drop(connection);

    let reopened = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened
            .connection
            .query_row("SELECT COUNT(*) FROM file_type_detections", [], |row| row
                .get::<_, i64>(0),)?,
        0
    );
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn v15_canvas_board_migration_is_additive_atomic_and_reopenable() -> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v14_catalog(&database_path)?;
    let legacy_board_id = Uuid::new_v4();
    connection.execute(
        "INSERT INTO boards (id, name, created_at, updated_at) VALUES (?1, 'Legacy', 1, 1)",
        [legacy_board_id],
    )?;
    let faulty_migration = format!(
        "{}\nSELECT missing_column FROM boards;",
        include_str!("../migrations/0015_canvas_boards.sql")
    );
    assert!(
        apply_migration(
            &mut connection,
            CANVAS_BOARDS_MIGRATION_VERSION,
            &faulty_migration
        )
        .is_err()
    );
    assert_eq!(
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION
    );
    assert_eq!(
        connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('boards') WHERE name IN ('root_id', 'is_default')",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        0
    );
    drop(connection);

    let reopened = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened.connection.query_row(
            "SELECT name FROM boards WHERE id = ?1 AND root_id IS NULL AND is_default = 0",
            [legacy_board_id],
            |row| row.get::<_, String>(0),
        )?,
        "Legacy"
    );
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('roots') WHERE name = 'preferred_scan_depth'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert_eq!(
        reopened.connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('active_root_scans') WHERE name = 'scan_depth'",
            [],
            |row| row.get::<_, i64>(0),
        )?,
        1
    );
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    Ok(())
}

#[test]
fn v17_source_query_migration_preserves_legacy_data_and_rolls_back_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let mut connection = prepare_v14_catalog(&database_path)?;
    apply_migration(
        &mut connection,
        CANVAS_BOARDS_MIGRATION_VERSION,
        include_str!("../migrations/0015_canvas_boards.sql"),
    )?;
    apply_migration(
        &mut connection,
        SCAN_SCOPE_MIGRATION_VERSION,
        include_str!("../migrations/0016_scan_scope.sql"),
    )?;
    let mut store = CatalogStore {
        connection,
        fts5_enabled: false,
        viewer_session_cache: crate::viewer_session::ValidationCache::default(),
    };
    let root_id = Uuid::new_v4();
    let asset_id = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root_id,
        path: temporary.path().join("library"),
        volume_id: None,
        created_at: 1,
    })?;
    store.upsert_asset(&test_asset(asset_id))?;
    // Seed the historical location contract; today's writer resets the v19 availability flag.
    let legacy_location = Uuid::new_v4();
    let relative_key = NativePathKey::from_relative_path(Path::new("image.jpg"))?;
    store.connection.execute(
        "INSERT INTO asset_locations (location_id, asset_id, root_id, relative_path, relative_path_key,
           relative_path_display, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search)
         VALUES (?1, ?2, ?3, 'image.jpg', ?4, 'image.jpg', 1, 100, 1, 1, ?5)",
        params![
            legacy_location,
            asset_id,
            root_id,
            relative_key.as_blob(),
            asset_id.to_string()
        ],
    )?;
    // Seed the v16 fixture through its original SQL contract. The current note
    // writer also updates source-query revisions, whose tables arrive in v17.
    store.connection.execute(
        "INSERT INTO asset_metadata (asset_id, namespace, key, value_json)
         VALUES (?1, ?2, ?3, json_quote(?4))",
        params![
            asset_id,
            super::assets::USER_NOTE_NAMESPACE,
            super::assets::USER_NOTE_KEY,
            "Legacy note"
        ],
    )?;
    let edit = GeometryEdit::default().rotate_clockwise();
    store.save_geometry_edit(asset_id, &edit, 2)?;
    let rect = CanvasRect {
        x: 10.0,
        y: 20.0,
        width: 300.0,
        height: 200.0,
    };
    let location_id = legacy_v16_browse_fixture(&store, root_id)?.assets[0].location_key;
    let legacy_board = Uuid::new_v4();
    store.connection.execute("INSERT INTO boards(id, name, created_at, updated_at, root_id, is_default) VALUES (?1, 'Canvas', 3, 3, ?2, 1)", params![legacy_board, root_id])?;
    store.connection.execute("INSERT INTO board_nodes(id, board_id, asset_id, location_id, node_kind, x, y, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, 'asset', ?5, ?6, ?7, ?8, 3)", params![Uuid::new_v4(), legacy_board, asset_id, location_id, rect.x, rect.y, rect.width, rect.height])?;
    let before = legacy_v16_browse_fixture(&store, root_id)?;
    let faulty = format!(
        "{}\nSELECT missing_column FROM roots;",
        include_str!("../migrations/0017_source_queries.sql")
    );
    assert!(apply_migration(&mut store.connection, SOURCE_QUERY_MIGRATION_VERSION, &faulty).is_err());
    assert_eq!(store.schema_version()?, SCAN_SCOPE_MIGRATION_VERSION);
    assert_eq!(store.connection.query_row(
        "SELECT COUNT(*) FROM sqlite_schema WHERE name IN ('chosen_sources', 'source_queries', 'source_query_members', 'source_query_items')",
        [], |row| row.get::<_, i64>(0))?, 0);
    assert_eq!(legacy_v16_browse_fixture(&store, root_id)?, before);
    drop(store);
    let reopened = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
    assert!(reopened.chosen_sources()?.is_empty());
    assert_eq!(reopened.list_browse_assets(root_id, 0, 20)?, before);
    assert_eq!(reopened.asset_note(asset_id)?.as_deref(), Some("Legacy note"));
    assert_eq!(reopened.geometry_edit(asset_id)?, Some(edit));
    assert!(foreign_key_check_is_clean(&reopened.connection)?);
    reopened.quick_check()?;
    Ok(())
}

pub fn legacy_v16_browse_fixture(store: &CatalogStore, root_id: Uuid) -> Result<BrowsePage, CatalogError> {
    // Snapshot every legacy browse field with v16 SQL, so migration rollback assertions
    // do not accidentally depend on availability columns introduced by v19.
    let mut statement = store.connection.prepare(
        "SELECT assets.id, locations.root_id, COALESCE(roots.path_display, roots.path),
           locations.relative_path, assets.media_type, assets.width, assets.height,
           assets.rating, assets.favorite, assets.label, assets.missing, assets.geometry_revision,
           COALESCE(geometry.quarter_turns, 0), COALESCE(geometry.straighten_degrees, 0),
           geometry.crop_x, geometry.crop_y, geometry.crop_width, geometry.crop_height,
           NULL, locations.location_id, node.x, node.y, node.width, node.height
         FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
         JOIN assets ON assets.id = locations.asset_id
         LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
         LEFT JOIN boards board ON board.root_id = locations.root_id AND board.is_default = 1
         LEFT JOIN board_nodes node ON node.board_id = board.id AND node.location_id = locations.location_id
         WHERE locations.root_id = ?1 AND locations.path_key_verified = 1 AND assets.missing = 0
         ORDER BY locations.relative_path COLLATE NOCASE, assets.id",
    )?;
    let stored = statement
        .query_map([root_id], |row| {
            super::browse::stored_browse_asset_from_row(row, 0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let assets = stored
        .into_iter()
        .map(super::browse::StoredBrowseAsset::try_into_browse_asset)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(BrowsePage {
        root_id,
        total: assets.len(),
        offset: 0,
        assets,
    })
}

fn write_scope_png(path: &Path, pixel: [u8; 4]) -> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    ImageBuffer::from_pixel(8, 8, Rgba(pixel)).save_with_format(path, ImageFormat::Png)?;
    Ok(())
}

fn browse_by_relative_path<'a>(page: &'a BrowsePage, relative_path: &str) -> Option<&'a BrowseAssetRecord> {
    page.assets
        .iter()
        .find(|asset| asset.relative_path == relative_path)
}

#[test]
fn direct_rescan_preserves_recursive_descendants_and_notes() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    write_scope_png(&root.join("sibling-a.png"), [10, 20, 30, 255])?;
    write_scope_png(&root.join("sibling-b.png"), [40, 50, 60, 255])?;
    write_scope_png(&root.join("sub/nested.png"), [70, 80, 90, 255])?;

    let mut store = CatalogStore::open_in_memory(true)?;
    let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
    let root_id = recursive.progress.root_id;
    let page = store.list_browse_assets(root_id, 0, 20)?;
    assert_eq!(page.total, 3);
    let nested = browse_by_relative_path(&page, "sub/nested.png").ok_or("missing nested location")?;
    let nested_id = nested.asset_id;
    store.set_asset_note(nested_id, "keep nested note")?;
    store.update_asset_classifications(
        &[AssetClassificationUpdate {
            asset_id: nested_id,
            rating: 5,
            favorite: true,
            label: Some("blue".to_owned()),
        }],
        20,
    )?;

    let direct_options = atlas_library_scanner::ScanOptions {
        recursive: false,
        include_hidden: false,
        max_entries: None,
    };
    let direct = reconcile_directory_snapshot_with_options(&mut store, root, 30, direct_options)?;
    assert_eq!(direct.scan_depth, atlas_library_scanner::ScanDepth::Direct);
    let after = store.list_browse_assets(root_id, 0, 20)?;
    assert_eq!(after.total, 3);
    let nested_after =
        browse_by_relative_path(&after, "sub/nested.png").ok_or("nested location disappeared")?;
    assert!(!nested_after.missing);
    assert_eq!(store.asset_note(nested_id)?, Some("keep nested note".to_owned()));
    let classified = after
        .assets
        .iter()
        .find(|asset| asset.asset_id == nested_id)
        .ok_or("nested classification missing")?;
    assert_eq!(classified.rating, 5);
    assert!(classified.favorite);
    assert_eq!(classified.label.as_deref(), Some("blue"));
    let last_depth: String = store.connection.query_row(
        "SELECT last_scan_depth FROM root_scan_state WHERE root_id = ?1",
        [root_id],
        |row| row.get(0),
    )?;
    assert_eq!(last_depth, "direct");
    let preferred: String = store.connection.query_row(
        "SELECT preferred_scan_depth FROM roots WHERE id = ?1",
        [root_id],
        |row| row.get(0),
    )?;
    assert_eq!(preferred, "direct");
    Ok(())
}

#[test]
fn direct_rescan_reconciles_only_missing_direct_siblings() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    write_scope_png(&root.join("sibling-a.png"), [11, 21, 31, 255])?;
    write_scope_png(&root.join("sibling-b.png"), [41, 51, 61, 255])?;
    write_scope_png(&root.join("sub/nested.png"), [71, 81, 91, 255])?;

    let mut store = CatalogStore::open_in_memory(true)?;
    let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
    let root_id = recursive.progress.root_id;
    std::fs::remove_file(root.join("sibling-a.png"))?;

    let direct_options = atlas_library_scanner::ScanOptions {
        recursive: false,
        include_hidden: false,
        max_entries: None,
    };
    let summary_completion = reconcile_directory_snapshot_with_options(&mut store, root, 40, direct_options)?;
    assert_eq!(
        summary_completion.scan_depth,
        atlas_library_scanner::ScanDepth::Direct
    );
    let after = store.list_browse_assets(root_id, 0, 20)?;
    assert_eq!(after.total, 2);
    assert!(browse_by_relative_path(&after, "sibling-a.png").is_none());
    assert!(browse_by_relative_path(&after, "sibling-b.png").is_some());
    let nested = browse_by_relative_path(&after, "sub/nested.png").ok_or("nested should stay")?;
    assert!(!nested.missing);
    Ok(())
}

#[test]
fn direct_rescan_restores_a_returned_file_with_the_same_identity() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let archive = tempfile::tempdir()?;
    let root = directory.path();
    let path = root.join("keep.png");
    write_scope_png(&path, [2, 4, 6, 255])?;
    write_scope_png(&root.join("sub/nested.png"), [7, 8, 9, 255])?;
    let direct = atlas_library_scanner::ScanOptions {
        recursive: false,
        include_hidden: false,
        max_entries: None,
    };
    let mut store = CatalogStore::open_in_memory(true)?;
    let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
    let root_id = recursive.progress.root_id;
    let nested_id = {
        let page = store.list_browse_assets(root_id, 0, 10)?;
        browse_by_relative_path(&page, "sub/nested.png")
            .ok_or("missing nested asset")?
            .asset_id
    };
    reconcile_directory_snapshot_with_options(&mut store, root, 20, direct)?;
    let (asset_id, location_id) = {
        let page = store.list_browse_assets(root_id, 0, 10)?;
        let original = browse_by_relative_path(&page, "keep.png").ok_or("missing keep.png")?;
        (original.asset_id, original.location_key)
    };
    store.update_asset_classification(asset_id, 5, true, Some("red"), 21)?;
    store.set_asset_note(asset_id, "Persiste après retour")?;
    let edit = GeometryEdit::default().rotate_clockwise();
    store.save_geometry_edit(asset_id, &edit, 22)?;

    std::fs::rename(&path, archive.path().join("keep.png"))?;
    reconcile_directory_snapshot_with_options(&mut store, root, 30, direct)?;
    let while_missing = store.list_browse_assets(root_id, 0, 10)?;
    assert!(browse_by_relative_path(&while_missing, "keep.png").is_none());
    let nested_while_missing =
        browse_by_relative_path(&while_missing, "sub/nested.png").ok_or("nested disappeared")?;
    assert_eq!(nested_while_missing.asset_id, nested_id);
    assert!(!nested_while_missing.missing);

    std::fs::rename(archive.path().join("keep.png"), &path)?;
    reconcile_directory_snapshot_with_options(&mut store, root, 50, direct)?;
    let returned = store.list_browse_assets(root_id, 0, 10)?;
    let keep = browse_by_relative_path(&returned, "keep.png").ok_or("keep.png did not return")?;
    assert_eq!(keep.asset_id, asset_id);
    assert_eq!(keep.location_key, location_id);
    assert_eq!(keep.rating, 5);
    assert!(keep.favorite);
    assert_eq!(keep.label.as_deref(), Some("red"));
    assert!(!keep.missing);
    assert_eq!(keep.quarter_turns, 1);
    assert_eq!(
        store.asset_note(asset_id)?,
        Some("Persiste après retour".to_owned())
    );
    let nested = browse_by_relative_path(&returned, "sub/nested.png").ok_or("nested disappeared")?;
    assert_eq!(nested.asset_id, nested_id);
    assert!(!nested.missing);
    Ok(())
}

#[test]
fn scan_completion_rejects_a_mismatched_filesystem_scope() -> Result<(), Box<dyn std::error::Error>> {
    use atlas_library_scanner::{ScanOptions, ScanSession};

    let directory = tempfile::tempdir()?;
    write_scope_png(&directory.path().join("photo.png"), [1, 2, 3, 255])?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
    store.begin_scan_at_with_depth(
        &session.progress(),
        10,
        110,
        atlas_library_scanner::ScanDepth::Direct,
    )?;
    while let Some(batch) = session.next_batch(256) {
        store.apply_scan_batch_at(&batch, 11, 111)?;
    }
    let completion = session.finish()?;
    let Err(error) = store.complete_scan_at(&completion, 12) else {
        return Err("recursive completion must not close a direct lease".into());
    };
    assert!(matches!(
        error,
        CatalogError::ScanScopeConflict { scan_id } if scan_id == completion.progress.scan_id
    ));
    Ok(())
}

#[test]
fn claimed_extension_is_conservative_for_compounds_and_canonical_for_simple_ascii()
-> Result<(), Box<dyn std::error::Error>> {
    for (name, expected) in [
        ("photo.JPG", Some("jpg")),
        ("tar.gz", None),
        ("photo.final.jpg", None),
        (".hidden", None),
    ] {
        let key = NativePathKey::from_relative_path(Path::new(name))?;
        assert_eq!(claimed_extension_for_relative_path(&key)?.as_deref(), expected);
    }
    Ok(())
}

fn insert_pending_generation_root(
    store: &mut CatalogStore,
    ordinal: u128,
    authoritative: bool,
) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
    let root_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(1));
    let asset_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(2));
    let location_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(3));
    let generation = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(4));
    #[cfg(unix)]
    let root_path = PathBuf::from(format!("/private/infinite-viewer-pending-{ordinal}"));
    #[cfg(windows)]
    let root_path = PathBuf::from(format!(r"C:\infinite-viewer-pending-{ordinal}"));
    let root_key = NativePathKey::from_absolute_path(&root_path)?;
    let relative_display = "image.png";
    let relative_key = NativePathKey::from_relative_path(Path::new(relative_display))?;
    #[cfg(unix)]
    let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
        device: 1,
        inode: u64::try_from(ordinal.saturating_add(1))?,
    })?;
    #[cfg(windows)]
    let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
        volume_serial: 1,
        file_id: ordinal.saturating_add(1).to_be_bytes(),
    })?;
    let transaction = store.connection.transaction()?;
    transaction.execute(
        "INSERT INTO roots (
           id, path, created_at, path_key, path_display, path_key_verified
         ) VALUES (?1, ?2, 1, ?3, ?2, 1)",
        params![root_id, root_key.display_lossy(), root_key.as_blob()],
    )?;
    transaction.execute(
        "INSERT INTO assets (id, media_type, created_at, updated_at)
         VALUES (?1, 'image/png', 1, 1)",
        [asset_id],
    )?;
    transaction.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at,
           discovered_count, issue_count, last_completed_scan_id
         ) VALUES (?1, 1, 2, 1, 0, ?2)",
        params![root_id, authoritative.then_some(generation)],
    )?;
    transaction.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_key,
           relative_path_display, file_id_key, path_key_verified, byte_size,
           modified_at, modified_at_seconds, modified_at_nanoseconds,
           last_seen_at, asset_id_search
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, 1, 1, 1000, 1, 1, 1, ?7)",
        params![
            location_id,
            asset_id,
            root_id,
            relative_display,
            relative_key.as_blob(),
            file_id.as_blob(),
            asset_id.to_string(),
        ],
    )?;
    transaction.commit()?;
    Ok((root_id, generation))
}

async fn publish_pending_generation_hit(
    store: &mut CatalogStore,
    root_id: Uuid,
    generation: Uuid,
    descriptor: &DetectorDescriptor,
) -> Result<(), Box<dyn std::error::Error>> {
    let page = store.list_file_type_candidates(root_id, descriptor, generation, None, 1)?;
    let candidate = page.candidates.first().ok_or("missing file type candidate")?;
    let detected = detect_file_type_candidate(candidate, descriptor).await?;
    let status = store.publish_file_type_detection(
        root_id,
        generation,
        candidate.relative_path_key(),
        candidate.claimed_extension(),
        candidate.fingerprint(),
        descriptor,
        &detected,
    )?;
    if status != FileTypeDetectionPublishStatus::Stored {
        return Err("file type fixture publication was stale".into());
    }
    Ok(())
}

#[tokio::test]
async fn pending_generations_are_authoritative_model_scoped_ordered_and_keyset_paginated()
-> Result<(), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let descriptor_a = file_type_descriptor("resume-model-a")?;
    let descriptor_b = file_type_descriptor("resume-model-b")?;
    let mut fixtures = Vec::new();
    for ordinal in 1..=6 {
        fixtures.push(insert_pending_generation_root(&mut store, ordinal, true)?);
    }
    let unsafe_root = insert_pending_generation_root(&mut store, 7, false)?.0;
    publish_pending_generation_hit(&mut store, fixtures[1].0, fixtures[1].1, &descriptor_a).await?;
    publish_pending_generation_hit(&mut store, fixtures[2].0, fixtures[2].1, &descriptor_b).await?;

    let expected_a = fixtures
        .iter()
        .copied()
        .filter(|(root_id, _)| *root_id != fixtures[1].0)
        .collect::<Vec<_>>();
    let mut cursor = None;
    let mut observed = Vec::new();
    loop {
        let page = store.list_file_type_pending_generations(&descriptor_a, cursor, 2)?;
        observed.extend(
            page.generations
                .iter()
                .map(|entry| (entry.root_id, entry.generation)),
        );
        let Some(next) = page.next_after_root_id else {
            break;
        };
        cursor = Some(next);
    }
    assert_eq!(observed, expected_a);
    assert!(observed.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(!observed.iter().any(|(root_id, _)| *root_id == unsafe_root));

    let page_b = store.list_file_type_pending_generations(&descriptor_b, None, 128)?;
    assert!(
        !page_b
            .generations
            .iter()
            .any(|entry| entry.root_id == fixtures[2].0)
    );
    assert!(
        page_b
            .generations
            .iter()
            .any(|entry| entry.root_id == fixtures[1].0)
    );
    assert!(matches!(
        store.list_file_type_pending_generations(&descriptor_a, None, 0),
        Err(CatalogError::InvalidFileTypePendingGenerationQuery)
    ));
    assert!(matches!(
        store.list_file_type_pending_generations(&descriptor_a, None, 129),
        Err(CatalogError::InvalidFileTypePendingGenerationQuery)
    ));
    Ok(())
}

#[tokio::test]
async fn pending_generation_and_candidate_loader_agree_on_claimed_extension_corruption()
-> Result<(), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let descriptor = file_type_descriptor("claim-fence")?;
    let (root_id, generation) = insert_pending_generation_root(&mut store, 1, true)?;
    publish_pending_generation_hit(&mut store, root_id, generation, &descriptor).await?;
    assert!(
        store
            .list_file_type_pending_generations(&descriptor, None, 8)?
            .generations
            .is_empty()
    );

    store.connection.execute(
        "UPDATE file_type_detections
         SET claimed_extension = 'jpg'
         WHERE root_id = ?1",
        [root_id],
    )?;

    let pending = store.list_file_type_pending_generations(&descriptor, None, 8)?;
    assert_eq!(
        pending.generations,
        [super::FileTypePendingGeneration { root_id, generation }]
    );
    let candidates = store.list_file_type_candidates(root_id, &descriptor, generation, None, 8)?;
    assert_eq!(candidates.candidates.len(), 1);
    assert_eq!(candidates.candidates[0].claimed_extension(), Some("png"));
    Ok(())
}

#[test]
fn pending_generation_resume_api_is_available_after_v13_migration() -> Result<(), Box<dyn std::error::Error>>
{
    let directory = tempfile::tempdir()?;
    let database_path = directory.path().join("catalog.sqlite3");
    drop(prepare_v13_catalog(&database_path)?);
    let mut store = CatalogStore::open(&CatalogStoreConfig {
        database_path,
        enable_wal: false,
        enable_fts5: false,
    })?;
    let (root_id, generation) = insert_pending_generation_root(&mut store, 1, true)?;
    let page = store.list_file_type_pending_generations(&file_type_descriptor("migrated")?, None, 8)?;
    assert_eq!(
        page.generations,
        [super::FileTypePendingGeneration { root_id, generation }]
    );
    assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
    store.quick_check()?;
    Ok(())
}

#[test]
fn pending_generation_resweep_observes_generation_changes_across_pages()
-> Result<(), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = insert_pending_generation_root(&mut store, 1, true)?;
    let second = insert_pending_generation_root(&mut store, 2, true)?;
    let descriptor = file_type_descriptor("race")?;
    let first_page = store.list_file_type_pending_generations(&descriptor, None, 1)?;
    assert_eq!(first_page.generations[0].root_id, first.0);
    let next = first_page.next_after_root_id.ok_or("missing resume cursor")?;
    let replacement_first = Uuid::from_u128(u128::MAX - 1);
    let replacement_second = Uuid::from_u128(u128::MAX);
    store.connection.execute(
        "UPDATE root_scan_state SET last_completed_scan_id = ?2 WHERE root_id = ?1",
        params![first.0, replacement_first],
    )?;
    store.connection.execute(
        "UPDATE root_scan_state SET last_completed_scan_id = ?2 WHERE root_id = ?1",
        params![second.0, replacement_second],
    )?;
    let second_page = store.list_file_type_pending_generations(&descriptor, Some(next), 1)?;
    assert_eq!(
        second_page.generations,
        [super::FileTypePendingGeneration {
            root_id: second.0,
            generation: replacement_second,
        }]
    );
    let resweep = store.list_file_type_pending_generations(&descriptor, None, 1)?;
    assert_eq!(resweep.generations[0].generation, replacement_first);
    Ok(())
}

fn pending_generation_sweep_vm_steps(root_count: usize) -> Result<u64, Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(true)?;
    for ordinal in 1..=root_count {
        insert_pending_generation_root(&mut store, u128::try_from(ordinal)?, true)?;
    }
    let callbacks = Arc::new(AtomicU64::new(0));
    let observed = Arc::clone(&callbacks);
    store.connection.progress_handler(
        100,
        Some(move || {
            observed.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    let descriptor = file_type_descriptor("resume-perf")?;
    let mut cursor = None;
    let mut count = 0_usize;
    loop {
        let page = store.list_file_type_pending_generations(&descriptor, cursor, 128)?;
        count = count.saturating_add(page.generations.len());
        let Some(next) = page.next_after_root_id else {
            break;
        };
        cursor = Some(next);
    }
    store.connection.progress_handler(0, None::<fn() -> bool>)?;
    assert_eq!(count, root_count);
    Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
}

fn cached_pending_generation_vm_steps(
    location_count: usize,
    leave_last_miss: bool,
) -> Result<u64, Box<dyn std::error::Error>> {
    let (store, root_id, _generation) = file_type_candidate_store(location_count)?;
    let descriptor = file_type_descriptor("resume-cached-perf")?;
    store.connection.execute(
        "INSERT INTO file_type_detections (
           location_id, root_id, relative_path_key, claimed_extension, file_id_key,
           byte_size, modified_at_seconds, modified_at_nanoseconds,
           detector_id, adapter_version, model_version, detector_mode,
           label, mime_type, type_group, score, decision, extension_assessment,
           created_at_ms, updated_at_ms
         )
         SELECT location_id, root_id, relative_path_key, 'png', file_id_key,
                byte_size, modified_at_seconds, modified_at_nanoseconds,
                ?1, ?2, ?3, ?4, 'png', 'image/png', 'image', 1000000,
                'trusted', 'match', 1, 1
         FROM asset_locations
         WHERE root_id = ?5",
        params![
            descriptor.detector_id(),
            descriptor.adapter_version(),
            descriptor.model_version(),
            descriptor.mode(),
            root_id,
        ],
    )?;
    if leave_last_miss {
        store.connection.execute(
            "DELETE FROM file_type_detections
             WHERE location_id = (
               SELECT MAX(location_id) FROM asset_locations WHERE root_id = ?1
             )",
            [root_id],
        )?;
    }
    let callbacks = Arc::new(AtomicU64::new(0));
    let observed = Arc::clone(&callbacks);
    store.connection.progress_handler(
        100,
        Some(move || {
            observed.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    let pending = store.list_file_type_pending_generations(&descriptor, None, 128)?;
    store.connection.progress_handler(0, None::<fn() -> bool>)?;
    assert_eq!(pending.generations.is_empty(), !leave_last_miss);
    Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
}

#[test]
fn pending_generation_cursor_range_seeks_and_sweep_growth_is_linear() -> Result<(), Box<dyn std::error::Error>>
{
    let (store, root_id, _generation) = file_type_candidate_store(1)?;
    let descriptor = file_type_descriptor("explain")?;
    let explain = format!(
        "EXPLAIN QUERY PLAN {}",
        super::file_type::FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL
    );
    let details = store
        .connection
        .prepare(&explain)?
        .query_map(
            params![
                root_id,
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                2_i64,
            ],
            |row| row.get::<_, String>(3),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        details.iter().any(|detail| detail.contains("root_id>?")),
        "pending generation cursor must use a root ID range seek: {details:?}"
    );
    let small = pending_generation_sweep_vm_steps(500)?;
    let large = pending_generation_sweep_vm_steps(1_000)?;
    assert!(
        large <= small.saturating_mul(3),
        "doubling pending roots must remain linear: 500 used {small} VM steps, 1000 used {large}"
    );
    for leave_last_miss in [false, true] {
        let small = cached_pending_generation_vm_steps(5_000, leave_last_miss)?;
        let large = cached_pending_generation_vm_steps(10_000, leave_last_miss)?;
        assert!(
            large <= small.saturating_mul(3),
            "doubling a cached root must remain linear (late miss={leave_last_miss}): 5k used {small} VM steps, 10k used {large}"
        );
    }
    Ok(())
}

fn file_type_candidate_store(
    location_count: usize,
) -> Result<(CatalogStore, Uuid, Uuid), Box<dyn std::error::Error>> {
    #[cfg(unix)]
    let root_path = Path::new("/private/infinite-viewer-file-type-benchmark");
    #[cfg(windows)]
    let root_path = Path::new(r"C:\infinite-viewer-file-type-benchmark");
    let root_key = NativePathKey::from_absolute_path(root_path)?;
    let root_id = Uuid::from_u128(u128::MAX - 2);
    let asset_id = Uuid::from_u128(u128::MAX - 1);
    let scan_id = Uuid::from_u128(u128::MAX);
    #[cfg(unix)]
    let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 1 })?;
    #[cfg(windows)]
    let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
        volume_serial: 1,
        file_id: [1; 16],
    })?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let transaction = store.connection.transaction()?;
    transaction.execute(
        "INSERT INTO roots (
           id, path, created_at, path_key, path_display, path_key_verified
         ) VALUES (?1, ?2, 1, ?3, ?2, 1)",
        params![root_id, root_key.display_lossy(), root_key.as_blob()],
    )?;
    transaction.execute(
        "INSERT INTO assets (id, media_type, created_at, updated_at)
         VALUES (?1, 'image/png', 1, 1)",
        [asset_id],
    )?;
    transaction.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at,
           discovered_count, issue_count, last_completed_scan_id
         ) VALUES (?1, 1, 2, ?2, 0, ?3)",
        params![root_id, i64::try_from(location_count)?, scan_id],
    )?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO asset_locations (
               location_id, asset_id, root_id, relative_path, relative_path_key,
               relative_path_display, file_id_key, path_key_verified, byte_size,
               modified_at, modified_at_seconds, modified_at_nanoseconds,
               last_seen_at, asset_id_search
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, 1, 1, 1, 1, 1, 1, ?7)",
        )?;
        for index in 0..location_count {
            let display = format!("candidate-{index:05}.png");
            let relative_path_key = NativePathKey::from_relative_path(Path::new(&display))?;
            insert.execute(params![
                Uuid::from_u128(u128::try_from(index)?.saturating_add(1)),
                asset_id,
                root_id,
                display,
                relative_path_key.as_blob(),
                file_id.as_blob(),
                asset_id.to_string(),
            ])?;
        }
    }
    transaction.commit()?;
    Ok((store, root_id, scan_id))
}

fn file_type_candidate_sweep_vm_steps(location_count: usize) -> Result<u64, Box<dyn std::error::Error>> {
    let (store, root_id, scan_id) = file_type_candidate_store(location_count)?;
    let descriptor = file_type_descriptor("vm-steps")?;
    let callbacks = Arc::new(AtomicU64::new(0));
    let observed_callbacks = Arc::clone(&callbacks);
    store.connection.progress_handler(
        100,
        Some(move || {
            observed_callbacks.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    let mut cursor = None;
    let mut seen = 0_usize;
    loop {
        let page = store.list_file_type_candidates(root_id, &descriptor, scan_id, cursor, 128)?;
        seen = seen.saturating_add(page.candidates.len());
        let Some(next) = page.next_after_location_id else {
            break;
        };
        cursor = Some(next);
    }
    store.connection.progress_handler(0, None::<fn() -> bool>)?;
    assert_eq!(seen, location_count);
    Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
}

#[test]
fn file_type_cursor_uses_index_range_and_ten_thousand_sweep_is_linear()
-> Result<(), Box<dyn std::error::Error>> {
    let (store, root_id, _scan_id) = file_type_candidate_store(2)?;
    let explain = format!(
        "EXPLAIN QUERY PLAN {}",
        super::file_type::FILE_TYPE_CANDIDATES_AFTER_SQL
    );
    let details = store
        .connection
        .prepare(&explain)?
        .query_map(params![root_id, Uuid::from_u128(1), 129_i64], |row| {
            row.get::<_, String>(3)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        details.iter().any(|detail| {
            detail.contains("asset_locations_root_location_unique") && detail.contains("location_id>?")
        }),
        "cursor query must use a location ID range seek: {details:?}"
    );

    let small = file_type_candidate_sweep_vm_steps(5_000)?;
    let large = file_type_candidate_sweep_vm_steps(10_000)?;
    assert!(
        large <= small.saturating_mul(3),
        "doubling the candidate sweep must remain linear: 5k used {small} VM steps, 10k used {large}"
    );
    Ok(())
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one end-to-end cache test keeps every independent stale fence visible"
)]
async fn file_type_cache_is_exact_model_scoped_and_fail_closed() -> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgb};

    let directory = tempfile::tempdir()?;
    ImageBuffer::from_pixel(7, 5, Rgb([2_u8, 4, 6]))
        .save_with_format(directory.path().join("photo.JPG"), ImageFormat::Jpeg)?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let descriptor = file_type_descriptor("model-a")?;
    assert!(matches!(
        store.list_file_type_candidates(
            first.progress.root_id,
            &descriptor,
            first.progress.scan_id,
            None,
            0,
        ),
        Err(CatalogError::InvalidFileTypeCandidateQuery)
    ));
    assert!(matches!(
        store.list_file_type_candidates(
            first.progress.root_id,
            &descriptor,
            first.progress.scan_id,
            None,
            129,
        ),
        Err(CatalogError::InvalidFileTypeCandidateQuery)
    ));
    let page = store.list_file_type_candidates(
        first.progress.root_id,
        &descriptor,
        first.progress.scan_id,
        None,
        8,
    )?;
    assert_eq!(page.candidates.len(), 1);
    let candidate = &page.candidates[0];
    assert_eq!(candidate.claimed_extension(), Some("jpg"));
    let debug = format!("{candidate:?}");
    assert!(!debug.contains("photo.JPG"));
    assert!(debug.contains("[redacted]"));

    let failed_request_id = Uuid::new_v4();
    let failed_request = FileTypeDetectionRequest::new(
        failed_request_id,
        candidate.location_id(),
        candidate.absolute_path().clone(),
        candidate.fingerprint().clone(),
        candidate.claimed_extension().map(ToOwned::to_owned),
    )?;
    let failed_detector = FakeFileTypeDetector::scripted(
        descriptor.clone(),
        [(
            failed_request_id,
            FakeDetectionResponse::failed(DetectorErrorKind::Internal),
        )],
    );
    let failed_runner =
        FileTypeDetectionRunner::new(FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)?);
    assert!(matches!(
        failed_runner
            .detect(
                &failed_detector,
                &failed_request,
                &DetectionCancellation::default(),
            )
            .await,
        FileTypeDetectionOutcome::NotDetected(_)
    ));
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM file_type_detections", [], |row| row
                .get::<_, i64>(0))?,
        0,
        "failed outcomes cannot be published"
    );

    let detected = detect_file_type_candidate(candidate, &descriptor).await?;
    assert_eq!(
        store.publish_file_type_detection(
            first.progress.root_id,
            first.progress.scan_id,
            candidate.relative_path_key(),
            candidate.claimed_extension(),
            candidate.fingerprint(),
            &descriptor,
            &detected,
        )?,
        FileTypeDetectionPublishStatus::Stored
    );
    let stored = store
        .get_current_file_type_detection(first.progress.root_id, candidate.location_id(), &descriptor)?
        .ok_or(CatalogError::MalformedFileTypeDetection)?;
    assert_eq!(stored.label, "png");
    assert_eq!(
        store.connection.query_row(
            "SELECT claimed_extension FROM file_type_detections WHERE location_id = ?1",
            [candidate.location_id()],
            |row| row.get::<_, String>(0),
        )?,
        "jpg"
    );
    assert!(
        store
            .list_file_type_candidates(
                first.progress.root_id,
                &descriptor,
                first.progress.scan_id,
                None,
                8,
            )?
            .candidates
            .is_empty()
    );
    let model_b = file_type_descriptor("model-b")?;
    assert_eq!(
        store
            .list_file_type_candidates(first.progress.root_id, &model_b, first.progress.scan_id, None, 8,)?
            .candidates
            .len(),
        1
    );

    assert!(
        store
            .connection
            .execute(
                "UPDATE file_type_detections
                 SET claimed_extension = NULL, extension_assessment = 'mismatch'",
                [],
            )
            .is_err()
    );
    assert!(
        store
            .connection
            .execute(
                "UPDATE file_type_detections
                 SET decision = 'generic_fallback', extension_assessment = 'mismatch'",
                [],
            )
            .is_err()
    );

    let second = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
    assert!(matches!(
        store.list_file_type_candidates(
            first.progress.root_id,
            &descriptor,
            first.progress.scan_id,
            None,
            8,
        ),
        Err(CatalogError::FileTypeScanGenerationStale { .. })
    ));
    assert!(
        store
            .get_current_file_type_detection(second.progress.root_id, candidate.location_id(), &descriptor)?
            .is_some(),
        "unchanged exact evidence keeps cache valid across scans"
    );

    let changed_path_key = NativePathKey::from_relative_path(Path::new("renamed.JPG"))?;
    store.connection.execute(
        "UPDATE asset_locations SET relative_path_key = ?2 WHERE location_id = ?1",
        params![candidate.location_id(), changed_path_key.as_blob()],
    )?;
    assert!(
        store
            .get_current_file_type_detection(second.progress.root_id, candidate.location_id(), &descriptor)?
            .is_none()
    );
    assert_eq!(
        store.publish_file_type_detection(
            second.progress.root_id,
            second.progress.scan_id,
            candidate.relative_path_key(),
            candidate.claimed_extension(),
            candidate.fingerprint(),
            &descriptor,
            &detected,
        )?,
        FileTypeDetectionPublishStatus::Stale
    );
    store.connection.execute(
        "UPDATE asset_locations SET relative_path_key = ?2 WHERE location_id = ?1",
        params![candidate.location_id(), candidate.relative_path_key().as_blob()],
    )?;

    store.connection.execute(
        "UPDATE asset_locations
         SET modified_at_nanoseconds = (modified_at_nanoseconds + 1) % 1000000000
         WHERE location_id = ?1",
        [candidate.location_id()],
    )?;
    assert!(
        store
            .get_current_file_type_detection(second.progress.root_id, candidate.location_id(), &descriptor)?
            .is_none()
    );
    assert_eq!(
        store.publish_file_type_detection(
            second.progress.root_id,
            second.progress.scan_id,
            candidate.relative_path_key(),
            candidate.claimed_extension(),
            candidate.fingerprint(),
            &descriptor,
            &detected,
        )?,
        FileTypeDetectionPublishStatus::Stale
    );

    store
        .connection
        .execute_batch("PRAGMA ignore_check_constraints = ON;")?;
    store.connection.execute(
        "UPDATE file_type_detections SET score = 1000001 WHERE location_id = ?1",
        [candidate.location_id()],
    )?;
    store
        .connection
        .execute_batch("PRAGMA ignore_check_constraints = OFF;")?;
    assert!(matches!(
        store.get_current_file_type_detection(second.progress.root_id, candidate.location_id(), &descriptor),
        Err(CatalogError::MalformedFileTypeDetection)
    ));
    Ok(())
}

#[tokio::test]
async fn file_type_candidate_keyset_pagination_has_no_skip_and_hardlinks_are_independent()
-> Result<(), Box<dyn std::error::Error>> {
    use image::{ImageBuffer, ImageFormat, Rgba};

    let directory = tempfile::tempdir()?;
    let first = directory.path().join("image-000.png");
    ImageBuffer::from_pixel(2, 2, Rgba([1_u8, 2, 3, 255])).save_with_format(&first, ImageFormat::Png)?;
    for index in 1..140 {
        std::fs::copy(&first, directory.path().join(format!("image-{index:03}.png")))?;
    }
    #[cfg(unix)]
    std::fs::hard_link(&first, directory.path().join("hardlink.png"))?;

    let mut store = CatalogStore::open_in_memory(true)?;
    let completion = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
    let descriptor = file_type_descriptor("pagination")?;
    let expected = if cfg!(unix) { 141 } else { 140 };
    let mut cursor = None;
    let mut location_ids = Vec::new();
    loop {
        let page = store.list_file_type_candidates(
            completion.progress.root_id,
            &descriptor,
            completion.progress.scan_id,
            cursor,
            17,
        )?;
        let next = page.next_after_location_id;
        for candidate in page.candidates {
            location_ids.push(candidate.location_id());
            let detected = detect_file_type_candidate(&candidate, &descriptor).await?;
            assert_eq!(
                store.publish_file_type_detection(
                    completion.progress.root_id,
                    completion.progress.scan_id,
                    candidate.relative_path_key(),
                    candidate.claimed_extension(),
                    candidate.fingerprint(),
                    &descriptor,
                    &detected,
                )?,
                FileTypeDetectionPublishStatus::Stored
            );
        }
        let Some(next) = next else {
            break;
        };
        cursor = Some(next);
    }
    assert_eq!(location_ids.len(), expected);
    let unique = location_ids
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), expected);
    assert!(location_ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(
        store
            .list_file_type_candidates(
                completion.progress.root_id,
                &descriptor,
                completion.progress.scan_id,
                None,
                128,
            )?
            .candidates
            .is_empty(),
        "publishing while sweeping never skips or repeats a miss"
    );

    #[cfg(unix)]
    {
        let hardlink_file_id = store.connection.query_row(
            "SELECT file_id_key FROM asset_locations
             WHERE root_id = ?1 AND relative_path_display = 'hardlink.png'",
            [completion.progress.root_id],
            |row| row.get::<_, Vec<u8>>(0),
        )?;
        let hardlink_location_ids = store
            .connection
            .prepare(
                "SELECT location_id FROM asset_locations
                 WHERE root_id = ?1 AND file_id_key = ?2 ORDER BY location_id",
            )?
            .query_map(params![completion.progress.root_id, &hardlink_file_id], |row| {
                row.get::<_, Uuid>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(hardlink_location_ids.len(), 2);
        assert!(
            hardlink_location_ids
                .iter()
                .all(|location_id| location_ids.contains(location_id)),
            "each hardlink location owns an independent cache row"
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM asset_locations
                 WHERE root_id = ?1 AND file_id_key = ?2",
                params![completion.progress.root_id, &hardlink_file_id],
                |row| row.get::<_, i64>(0),
            )?,
            2
        );
    }
    Ok(())
}
