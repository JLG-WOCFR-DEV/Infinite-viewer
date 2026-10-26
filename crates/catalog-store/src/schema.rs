//! Opening a catalogue: connection settings, the open lock, the migration table and integrity checks.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use atlas_native_file_id::{NativeFileIdKey, NativeFileIdProbe, probe_path};
use atlas_native_path_key::NativePathKey;
use fs2::FileExt;
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, CatalogStoreConfig, board_spatial,
    file_type::claimed_extension_for_relative_path, source_query, storage::bool_as_integer, viewer_session,
};

pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
static CATALOG_OPEN_LOCK: Mutex<()> = Mutex::new(());
pub const CORE_MIGRATION_VERSION: i64 = 1;
pub const FTS5_MIGRATION_VERSION: i64 = 2;
pub const BROWSE_MIGRATION_VERSION: i64 = 3;
const SEARCH_JOIN_MIGRATION_VERSION: i64 = 4;
const SEARCH_LAYOUT_MIGRATION_VERSION: i64 = 5;
pub const SCAN_LEASE_MIGRATION_VERSION: i64 = 6;
const NATIVE_PATH_MIGRATION_VERSION: i64 = 7;
pub const SNAPSHOT_STAGING_MIGRATION_VERSION: i64 = 8;
pub const LOCATION_OWNER_INDEX_MIGRATION_VERSION: i64 = 9;
pub const CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION: i64 = 10;
pub const RENAME_JOURNAL_MIGRATION_VERSION: i64 = 11;
pub const RENAME_LINEAGE_MIGRATION_VERSION: i64 = 12;
pub const SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION: i64 = 13;
pub const FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION: i64 = 14;
pub const CANVAS_BOARDS_MIGRATION_VERSION: i64 = 15;
pub const SCAN_SCOPE_MIGRATION_VERSION: i64 = 16;
pub const SOURCE_QUERY_MIGRATION_VERSION: i64 = 17;
const SOURCE_SELECTION_MIGRATION_VERSION: i64 = 18;
const FILE_LOCATION_AVAILABILITY_MIGRATION_VERSION: i64 = 19;
const RENAME_SOURCE_OWNERSHIP_MIGRATION_VERSION: i64 = 20;
const TRASH_JOURNAL_MIGRATION_VERSION: i64 = 21;
const MOODBOARD_MIGRATION_VERSION: i64 = 22;
const BOARD_OPERATIONS_MIGRATION_VERSION: i64 = 23;
const BOARD_SPATIAL_MIGRATION_VERSION: i64 = 24;
const BOARD_GEOMETRY_HISTORY_MIGRATION_VERSION: i64 = 25;
const BOARD_SIZE_HISTORY_MIGRATION_VERSION: i64 = 26;
const BOARD_PRESENCE_HISTORY_MIGRATION_VERSION: i64 = 27;
const VIEWER_SESSION_MIGRATION_VERSION: i64 = 28;
/// What applying one migration runs.
#[derive(Clone, Copy, Debug)]
pub enum MigrationStep {
    /// One SQL script, in its own immediate transaction.
    Script(&'static str),
    /// One SQL script, only for a catalogue that keeps the FTS5 search index.
    Fts5Script(&'static str),
    /// Rewrites stored locations to native path keys, checking integrity between steps.
    NativePaths,
    /// Stages the location snapshot tables, with the same checks.
    SnapshotStaging,
}

/// One schema version and how a catalogue reaches it from the previous one.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub version: i64,
    pub step: MigrationStep,
}

/// Every migration, in the order they apply. A catalogue at version N has applied every entry up to N, except
/// the FTS5 script when it was opened without full-text search. A new migration is a new last entry.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: CORE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0001_core.sql")),
    },
    Migration {
        version: FTS5_MIGRATION_VERSION,
        step: MigrationStep::Fts5Script(include_str!("../migrations/0002_fts5.sql")),
    },
    Migration {
        version: BROWSE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0003_browse.sql")),
    },
    Migration {
        version: SEARCH_JOIN_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0004_search_join.sql")),
    },
    Migration {
        version: SEARCH_LAYOUT_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0005_search_layout.sql")),
    },
    Migration {
        version: SCAN_LEASE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0006_scan_leases.sql")),
    },
    Migration {
        version: NATIVE_PATH_MIGRATION_VERSION,
        step: MigrationStep::NativePaths,
    },
    Migration {
        version: SNAPSHOT_STAGING_MIGRATION_VERSION,
        step: MigrationStep::SnapshotStaging,
    },
    Migration {
        version: LOCATION_OWNER_INDEX_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0009_asset_location_owner_index.sql")),
    },
    Migration {
        version: CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0010_cache_source_fingerprint.sql")),
    },
    Migration {
        version: RENAME_JOURNAL_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0011_rename_journal.sql")),
    },
    Migration {
        version: RENAME_LINEAGE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0012_rename_lineage.sql")),
    },
    Migration {
        version: SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0013_scan_source_fingerprint.sql")),
    },
    Migration {
        version: FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0014_file_type_detection_cache.sql")),
    },
    Migration {
        version: CANVAS_BOARDS_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0015_canvas_boards.sql")),
    },
    Migration {
        version: SCAN_SCOPE_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0016_scan_scope.sql")),
    },
    Migration {
        version: SOURCE_QUERY_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0017_source_queries.sql")),
    },
    Migration {
        version: SOURCE_SELECTION_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0018_source_selection_state.sql")),
    },
    Migration {
        version: FILE_LOCATION_AVAILABILITY_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0019_file_location_availability.sql")),
    },
    Migration {
        version: RENAME_SOURCE_OWNERSHIP_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0020_rename_source_ownership.sql")),
    },
    Migration {
        version: TRASH_JOURNAL_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0021_trash_journal.sql")),
    },
    Migration {
        version: MOODBOARD_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0022_moodboard_documents.sql")),
    },
    Migration {
        version: BOARD_OPERATIONS_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0023_board_operations.sql")),
    },
    Migration {
        version: BOARD_SPATIAL_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0024_board_spatial_index.sql")),
    },
    Migration {
        version: BOARD_GEOMETRY_HISTORY_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0025_board_geometry_history.sql")),
    },
    Migration {
        version: BOARD_SIZE_HISTORY_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0026_board_size_history.sql")),
    },
    Migration {
        version: BOARD_PRESENCE_HISTORY_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0027_board_presence_history.sql")),
    },
    Migration {
        version: VIEWER_SESSION_MIGRATION_VERSION,
        step: MigrationStep::Script(include_str!("../migrations/0028_viewer_session.sql")),
    },
];

/// The schema version this build writes: the version of the last migration.
pub const CURRENT_SCHEMA_VERSION: i64 = MIGRATIONS[MIGRATIONS.len() - 1].version;

impl CatalogStore {
    /// Opens or creates a file-backed catalogue and applies its migrations.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the parent directory, `SQLite` connection, configuration, or a
    /// migration cannot be completed.
    pub fn open(config: &CatalogStoreConfig) -> Result<Self, CatalogError> {
        ensure_parent_directory(&config.database_path)?;
        let mut connection = Connection::open(&config.database_path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        if migrations_are_complete(&connection, config.enable_fts5)? {
            configure_connection(&connection, config.enable_wal)?;
        } else {
            let _open_guard = CATALOG_OPEN_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _open_file_guard = acquire_catalog_open_lock(&config.database_path)?;
            // Another opener may have migrated the file while this process waited for the lock.
            // Reject unknown formats before even changing the persistent journal mode.
            migrations_are_complete(&connection, config.enable_fts5)?;
            configure_connection(&connection, config.enable_wal)?;
            apply_migrations(&mut connection, config.enable_fts5)?;
        }

        Ok(Self {
            connection,
            fts5_enabled: config.enable_fts5,
            viewer_session_cache: viewer_session::ValidationCache::default(),
        })
    }

    /// Opens an in-memory catalogue and applies its migrations.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when `SQLite` setup or a migration fails.
    pub fn open_in_memory(enable_fts5: bool) -> Result<Self, CatalogError> {
        let mut connection = Connection::open_in_memory()?;
        configure_connection(&connection, false)?;
        apply_migrations(&mut connection, enable_fts5)?;

        Ok(Self {
            connection,
            fts5_enabled: enable_fts5,
            viewer_session_cache: viewer_session::ValidationCache::default(),
        })
    }

    /// Reads the current catalogue schema version.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` query fails.
    pub fn schema_version(&self) -> Result<i64, CatalogError> {
        current_schema_version(&self.connection)
    }

    /// Reads `SQLite`'s active journal mode.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` pragma query fails.
    pub fn journal_mode(&self) -> Result<String, CatalogError> {
        self.connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(CatalogError::from)
    }

    /// Runs `SQLite`'s lightweight integrity check.
    ///
    /// # Errors
    ///
    /// Returns an error when the pragma query fails or `SQLite` reports an integrity problem.
    pub fn quick_check(&self) -> Result<(), CatalogError> {
        let result: String = self
            .connection
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if result == "ok" {
            Ok(())
        } else {
            Err(CatalogError::IntegrityCheckFailed(result))
        }
    }
}

fn ensure_parent_directory(database_path: &Path) -> Result<(), CatalogError> {
    if let Some(parent) = database_path.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn catalog_open_lock_path(database_path: &Path) -> PathBuf {
    let mut path = database_path.as_os_str().to_os_string();
    path.push(".open-lock");
    PathBuf::from(path)
}

pub fn acquire_catalog_open_lock(database_path: &Path) -> Result<File, CatalogError> {
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(catalog_open_lock_path(database_path))?;
    FileExt::lock_exclusive(&lock_file)?;
    Ok(lock_file)
}

pub fn configure_connection(connection: &Connection, enable_wal: bool) -> Result<(), CatalogError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    source_query::configure_query_functions(connection)?;
    board_spatial::configure_functions(connection)?;
    connection.create_scalar_function(
        "atlas_claimed_extension",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            let path_key = NativePathKey::from_blob(context.get::<Vec<u8>>(0)?)
                .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))?;
            claimed_extension_for_relative_path(&path_key)
                .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))
        },
    )?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA wal_autocheckpoint = 1000;",
    )?;

    if enable_wal {
        let journal_mode: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !journal_mode.eq_ignore_ascii_case("wal") {
            let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativePathMigrationStep {
    NativeBackfill,
    NativeReplacement,
    SnapshotBackfill,
    SnapshotReplacement,
}

const BOARD_NODE_SOURCE_SQL: &str = "INSERT INTO board_node_sources
         SELECT ?1, l.asset_id, l.location_id, l.root_id, r.path_key, l.relative_path_key,
                l.file_id_key, l.byte_size, l.modified_at_seconds, l.modified_at_nanoseconds,
                l.relative_path_display, a.media_type, a.width, a.height
         FROM asset_locations l JOIN roots r ON r.id = l.root_id JOIN assets a ON a.id = l.asset_id
         WHERE l.location_id = ?2
         ON CONFLICT(node_id) DO UPDATE SET
           original_asset_id = excluded.original_asset_id,
           original_location_id = excluded.original_location_id,
           original_root_id = excluded.original_root_id,
           root_path_key = excluded.root_path_key,
           relative_path_key = excluded.relative_path_key,
           file_id_key = excluded.file_id_key,
           byte_size = excluded.byte_size,
           modified_at_seconds = excluded.modified_at_seconds,
           modified_at_nanoseconds = excluded.modified_at_nanoseconds,
           relative_path_display = excluded.relative_path_display,
           media_type = excluded.media_type,
           image_width = excluded.image_width,
           image_height = excluded.image_height";

// The migrated and newly written Canvas nodes share the same private recovery evidence.
pub fn record_board_node_source(
    transaction: &Transaction<'_>,
    node_id: Uuid,
    location_id: Uuid,
) -> Result<(), CatalogError> {
    let changed = transaction.execute(BOARD_NODE_SOURCE_SQL, params![node_id, location_id])?;
    if changed != 1 {
        return Err(CatalogError::AssetLocationNotFound);
    }
    Ok(())
}

pub fn apply_migrations(connection: &mut Connection, enable_fts5: bool) -> Result<(), CatalogError> {
    apply_migrations_with_hook(connection, enable_fts5, &mut |_| Ok(()))
}

pub fn apply_migrations_with_hook(
    connection: &mut Connection,
    enable_fts5: bool,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    if migrations_are_complete(connection, enable_fts5)? {
        return Ok(());
    }
    apply_migrations_through(connection, enable_fts5, CURRENT_SCHEMA_VERSION, hook)
}

/// Applies every migration of [`MIGRATIONS`] up to and including `version`. Each one already recorded in
/// `schema_migrations` is skipped.
pub fn apply_migrations_through(
    connection: &mut Connection,
    enable_fts5: bool,
    version: i64,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version INTEGER PRIMARY KEY NOT NULL,
           applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
         ) STRICT;",
    )?;
    for migration in MIGRATIONS
        .iter()
        .take_while(|migration| migration.version <= version)
    {
        match migration.step {
            MigrationStep::Script(sql) => apply_migration(connection, migration.version, sql)?,
            MigrationStep::Fts5Script(sql) if enable_fts5 => {
                apply_migration(connection, migration.version, sql)?;
            }
            MigrationStep::Fts5Script(_) => {}
            MigrationStep::NativePaths => apply_native_path_migration(connection, hook)?,
            MigrationStep::SnapshotStaging => apply_snapshot_staging_migration(connection, hook)?,
        }
    }
    Ok(())
}

/// Opens a catalogue migrated only up to `version`, as an older build left it.
#[cfg(test)]
pub fn open_fixture_at(config: &CatalogStoreConfig, version: i64) -> Result<CatalogStore, CatalogError> {
    let mut connection = Connection::open(&config.database_path)?;
    configure_connection(&connection, config.enable_wal)?;
    apply_migrations_through(&mut connection, config.enable_fts5, version, &mut |_| Ok(()))?;
    Ok(CatalogStore {
        connection,
        fts5_enabled: config.enable_fts5,
        viewer_session_cache: viewer_session::ValidationCache::default(),
    })
}

pub fn migrations_are_complete(connection: &Connection, enable_fts5: bool) -> Result<bool, CatalogError> {
    let migration_table_exists = connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM sqlite_master
           WHERE type = 'table' AND name = 'schema_migrations'
         )",
        [],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if !migration_table_exists {
        return Ok(false);
    }
    let (newest_version, applied_count) = connection.query_row(
        "SELECT COALESCE(MAX(version), 0),
                COUNT(CASE WHEN version BETWEEN 1 AND ?1
                           AND (?2 = 1 OR version <> ?3) THEN 1 END)
         FROM schema_migrations",
        params![
            CURRENT_SCHEMA_VERSION,
            bool_as_integer(enable_fts5),
            FTS5_MIGRATION_VERSION,
        ],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
    )?;
    if newest_version > CURRENT_SCHEMA_VERSION {
        return Err(CatalogError::UnsupportedSchemaVersion {
            found: newest_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    let expected_count = CURRENT_SCHEMA_VERSION - i64::from(!enable_fts5);
    Ok(applied_count == expected_count)
}

pub fn apply_native_path_migration(
    connection: &mut Connection,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    let transaction = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let already_applied = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        [NATIVE_PATH_MIGRATION_VERSION],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if already_applied {
        transaction.commit()?;
        return Ok(());
    }

    transaction.execute_batch(include_str!("../migrations/0007_native_paths.sql"))?;
    let source_location_count: i64 =
        transaction.query_row("SELECT COUNT(*) FROM asset_locations_v6", [], |row| row.get(0))?;
    let root_paths = backfill_native_roots(&transaction)?;
    backfill_native_locations(&transaction, &root_paths)?;
    clear_ambiguous_native_location_keys(&transaction)?;
    let backfilled_location_count: i64 =
        transaction.query_row("SELECT COUNT(*) FROM asset_locations_v7", [], |row| row.get(0))?;
    if source_location_count != backfilled_location_count {
        return Err(CatalogError::IntegrityCheckFailed(format!(
            "native path migration changed location count from {source_location_count} to {backfilled_location_count}"
        )));
    }
    hook(NativePathMigrationStep::NativeBackfill)?;

    transaction.execute_batch(
        "DROP TABLE asset_locations_v6;
         ALTER TABLE asset_locations_v7 RENAME TO asset_locations;
         CREATE UNIQUE INDEX asset_locations_path_unique
           ON asset_locations(root_id, relative_path);
         CREATE INDEX asset_locations_file_id_idx
           ON asset_locations(root_id, file_id)
           WHERE file_id IS NOT NULL;
         CREATE INDEX asset_locations_root_seen_idx
           ON asset_locations(root_id, last_seen_at);
         CREATE INDEX asset_locations_root_search_idx
           ON asset_locations(root_id, asset_id_search);
         CREATE INDEX asset_locations_root_layout_idx
           ON asset_locations(root_id, relative_path COLLATE NOCASE, asset_id);
         CREATE INDEX asset_locations_root_scan_idx
           ON asset_locations(root_id, last_seen_scan_id);
         CREATE UNIQUE INDEX asset_locations_native_key_unique
           ON asset_locations(root_id, relative_path_key)
           WHERE relative_path_key IS NOT NULL;",
    )?;
    hook(NativePathMigrationStep::NativeReplacement)?;
    ensure_transaction_integrity(&transaction)?;
    transaction.execute(
        "INSERT INTO schema_migrations (version) VALUES (?1)",
        [NATIVE_PATH_MIGRATION_VERSION],
    )?;
    transaction.commit()?;
    Ok(())
}

pub fn apply_snapshot_staging_migration(
    connection: &mut Connection,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    let transaction = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let already_applied = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        [SNAPSHOT_STAGING_MIGRATION_VERSION],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if already_applied {
        transaction.commit()?;
        return Ok(());
    }

    transaction.execute_batch(include_str!("../migrations/0008_snapshot_staging.sql"))?;
    let source_location_count: i64 =
        transaction.query_row("SELECT COUNT(*) FROM asset_locations_v7", [], |row| row.get(0))?;
    transaction.execute(
        "INSERT INTO asset_locations_v8 (
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
           asset_id_search, last_seen_scan_id
         ) SELECT
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
           asset_id_search, last_seen_scan_id
         FROM asset_locations_v7",
        [],
    )?;
    let backfilled_location_count: i64 =
        transaction.query_row("SELECT COUNT(*) FROM asset_locations_v8", [], |row| row.get(0))?;
    if source_location_count != backfilled_location_count {
        return Err(CatalogError::IntegrityCheckFailed(format!(
            "snapshot staging migration changed location count from {source_location_count} to {backfilled_location_count}"
        )));
    }
    clear_ambiguous_root_path_keys(&transaction)?;
    hook(NativePathMigrationStep::SnapshotBackfill)?;

    transaction.execute_batch(
        "DROP TABLE asset_locations_v7;
         ALTER TABLE asset_locations_v8 RENAME TO asset_locations;
         CREATE INDEX asset_locations_file_id_idx
           ON asset_locations(root_id, file_id)
           WHERE file_id IS NOT NULL;
         CREATE INDEX asset_locations_file_id_key_idx
           ON asset_locations(root_id, file_id_key)
           WHERE file_id_key IS NOT NULL;
         CREATE INDEX asset_locations_root_relative_path_idx
           ON asset_locations(root_id, relative_path);
         CREATE INDEX asset_locations_root_seen_idx
           ON asset_locations(root_id, last_seen_at);
         CREATE INDEX asset_locations_root_search_idx
           ON asset_locations(root_id, asset_id_search);
         CREATE INDEX asset_locations_root_layout_idx
           ON asset_locations(root_id, relative_path COLLATE NOCASE, asset_id);
         CREATE INDEX asset_locations_root_display_layout_idx
           ON asset_locations(root_id, relative_path_display COLLATE NOCASE, location_id);
         CREATE INDEX asset_locations_root_scan_idx
           ON asset_locations(root_id, last_seen_scan_id);
         CREATE UNIQUE INDEX asset_locations_native_key_unique
           ON asset_locations(root_id, relative_path_key)
           WHERE relative_path_key IS NOT NULL;
         CREATE UNIQUE INDEX roots_native_path_key_unique
           ON roots(path_key)
           WHERE path_key IS NOT NULL;
         CREATE INDEX scan_observations_scan_file_id_key_idx
           ON scan_observations(scan_id, file_id_key)
           WHERE file_id_key IS NOT NULL;",
    )?;
    hook(NativePathMigrationStep::SnapshotReplacement)?;
    ensure_transaction_integrity(&transaction)?;
    transaction.execute(
        "INSERT INTO schema_migrations (version) VALUES (?1)",
        [SNAPSHOT_STAGING_MIGRATION_VERSION],
    )?;
    transaction.commit()?;
    Ok(())
}

fn clear_ambiguous_root_path_keys(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    transaction.execute(
        "UPDATE roots AS root
         SET path_key = NULL,
             path_key_verified = 0
         WHERE path_key IS NOT NULL
           AND EXISTS (
             SELECT 1
             FROM roots AS duplicate
             WHERE duplicate.path_key = root.path_key
               AND duplicate.id != root.id
           )",
        [],
    )?;
    Ok(())
}

#[derive(Debug)]
struct LegacyRootPath {
    path: String,
    verified: bool,
}

fn backfill_native_roots(
    transaction: &Transaction<'_>,
) -> Result<HashMap<Uuid, LegacyRootPath>, CatalogError> {
    let roots = {
        let mut statement = transaction.prepare("SELECT id, path FROM roots")?;
        statement
            .query_map([], |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut backfilled = HashMap::with_capacity(roots.len());
    for (root_id, legacy_path) in roots {
        let key = NativePathKey::from_absolute_path(Path::new(&legacy_path)).ok();
        // A v6 TEXT value containing U+FFFD may be a lossy rendering of one or more native
        // byte paths. It cannot safely select a new identity during migration.
        let verified = !legacy_path.contains('\u{fffd}')
            && key.as_ref().is_some_and(|_| Path::new(&legacy_path).is_dir());
        let directory_file_id_key = if verified {
            match probe_path(Path::new(&legacy_path)) {
                Ok(NativeFileIdProbe::Supported(key)) => Some(key),
                Ok(NativeFileIdProbe::Unsupported(_)) | Err(_) => None,
            }
        } else {
            None
        };
        transaction.execute(
            "UPDATE roots
             SET path_key = ?2,
                 path_display = ?3,
                 path_key_verified = ?4,
                 directory_file_id_key = ?5
             WHERE id = ?1",
            params![
                root_id,
                key.as_ref().filter(|_| verified).map(NativePathKey::as_blob),
                legacy_path,
                bool_as_integer(verified),
                directory_file_id_key.as_ref().map(NativeFileIdKey::as_blob),
            ],
        )?;
        backfilled.insert(
            root_id,
            LegacyRootPath {
                path: legacy_path,
                verified,
            },
        );
    }
    Ok(backfilled)
}

fn backfill_native_locations(
    transaction: &Transaction<'_>,
    roots: &HashMap<Uuid, LegacyRootPath>,
) -> Result<(), CatalogError> {
    type LegacyLocation = (
        Uuid,
        Uuid,
        String,
        Option<String>,
        i64,
        i64,
        i64,
        Option<String>,
        Option<Uuid>,
    );
    let locations = {
        let mut statement = transaction.prepare(
            "SELECT asset_id, root_id, relative_path, file_id, byte_size, modified_at, last_seen_at,
                    asset_id_search, last_seen_scan_id
             FROM asset_locations_v6",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, Uuid>(0)?,
                    row.get::<_, Uuid>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<Uuid>>(8)?,
                ))
            })?
            .collect::<Result<Vec<LegacyLocation>, _>>()?
    };
    for (
        asset_id,
        root_id,
        relative_path,
        file_id,
        byte_size,
        modified_at,
        last_seen_at,
        asset_id_search,
        last_seen_scan_id,
    ) in locations
    {
        let key = NativePathKey::from_relative_path(Path::new(&relative_path)).ok();
        let root = roots.get(&root_id);
        let verified = root.is_some_and(|root| {
            root.verified
                && !relative_path.contains('\u{fffd}')
                && key.is_some()
                && Path::new(&root.path).join(&relative_path).is_file()
        });
        let display = relative_path.clone();
        transaction.execute(
            "INSERT INTO asset_locations_v7 (
               location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
               file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
               asset_id_search, last_seen_scan_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                Uuid::new_v4(),
                asset_id,
                root_id,
                relative_path,
                key.as_ref().filter(|_| verified).map(NativePathKey::as_blob),
                display,
                file_id,
                bool_as_integer(verified),
                byte_size,
                modified_at,
                last_seen_at,
                asset_id_search,
                last_seen_scan_id,
            ],
        )?;
    }
    Ok(())
}

fn clear_ambiguous_native_location_keys(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    transaction.execute(
        "UPDATE asset_locations_v7 AS location
         SET relative_path_key = NULL,
             path_key_verified = 0
         WHERE relative_path_key IS NOT NULL
           AND EXISTS (
             SELECT 1
             FROM asset_locations_v7 AS duplicate
             WHERE duplicate.root_id = location.root_id
               AND duplicate.relative_path_key = location.relative_path_key
               AND duplicate.location_id != location.location_id
           )",
        [],
    )?;
    Ok(())
}

fn ensure_transaction_integrity(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    let foreign_key_issue = transaction
        .query_row("PRAGMA foreign_key_check", [], |row| row.get::<_, String>(0))
        .optional()?;
    if let Some(issue) = foreign_key_issue {
        return Err(CatalogError::ForeignKeyCheckFailed(issue));
    }
    let quick_check: String = transaction.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if quick_check != "ok" {
        return Err(CatalogError::IntegrityCheckFailed(quick_check));
    }
    Ok(())
}

pub fn apply_migration(connection: &mut Connection, version: i64, sql: &str) -> Result<(), CatalogError> {
    let transaction = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let already_applied = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        [version],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if already_applied {
        transaction.commit()?;
        return Ok(());
    }
    transaction.execute_batch(sql)?;
    transaction.execute("INSERT INTO schema_migrations (version) VALUES (?1)", [version])?;
    transaction.commit()?;
    Ok(())
}

pub fn current_schema_version(connection: &Connection) -> Result<i64, CatalogError> {
    connection
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(CatalogError::from)
}
