use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use catalog_store::{CatalogError, CatalogLease, CatalogLeaseError, CatalogStore, CatalogStoreConfig};
use fs2::FileExt;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};
use thiserror::Error;

const CATALOG_DIRECTORY: &str = "catalog";
const CANONICAL_DATABASE_NAME: &str = "infinite-viewer.sqlite3";
const LEGACY_DATABASE_NAME: &str = "atlas.sqlite3";
const MIGRATION_DATABASE_NAME: &str = ".infinite-viewer.sqlite3.migrating";
const MIGRATION_LOCK_NAME: &str = ".catalog-name-migration.lock";
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const BACKUP_TIMEOUT: Duration = Duration::from_mins(1);
const RETRY_DELAY: Duration = Duration::from_millis(10);
const BACKUP_PAGES_PER_STEP: i32 = 256;
// Background tasks may outlive managed application state. Retain the production
// lease until OS process teardown, after those tasks can no longer write.
static PROCESS_CATALOG: OnceLock<Arc<CatalogLease>> = OnceLock::new();

#[cfg(test)]
#[path = "catalog-ownership-tests.rs"]
mod ownership_tests;

#[derive(Debug, Error)]
pub enum CatalogMigrationError {
    #[error(transparent)]
    Ownership(#[from] CatalogLeaseError),
    #[error("Infinite Viewer catalogue migration I/O failed")]
    Io(#[from] io::Error),
    #[error("Infinite Viewer catalogue migration SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Infinite Viewer catalogue validation failed")]
    Catalog(#[from] CatalogError),
    #[error("Infinite Viewer catalogue quick_check failed: {0}")]
    Integrity(String),
    #[error("Infinite Viewer catalogue migration lock timed out")]
    LockTimeout,
    #[error("Infinite Viewer catalogue backup timed out")]
    BackupTimeout,
    #[error("Infinite Viewer catalogue backup returned an unsupported state")]
    UnsupportedBackupState,
}

#[must_use]
pub fn canonical_catalog_path(app_data_directory: &Path) -> PathBuf {
    app_data_directory
        .join(CATALOG_DIRECTORY)
        .join(CANONICAL_DATABASE_NAME)
}

/// Managed application state: ownership survives migration and every command using this path.
pub struct OwnedCatalog {
    lease: Arc<CatalogLease>,
}

impl OwnedCatalog {
    pub fn database_path(&self) -> &Path {
        self.lease.database_path()
    }

    pub fn retain_until_process_exit(&self) -> Result<(), CatalogMigrationError> {
        let retained = PROCESS_CATALOG.get_or_init(|| Arc::clone(&self.lease));
        if Arc::ptr_eq(retained, &self.lease) {
            Ok(())
        } else {
            Err(CatalogLeaseError::AlreadyOwned.into())
        }
    }
}

pub fn prepare_catalog_database(app_data_directory: &Path) -> Result<OwnedCatalog, CatalogMigrationError> {
    let lease = CatalogLease::acquire(&canonical_catalog_path(app_data_directory))?;
    prepare_owned_database(app_data_directory, lease.database_path())?;
    Ok(OwnedCatalog {
        lease: Arc::new(lease),
    })
}

fn prepare_owned_database(app_data_directory: &Path, canonical: &Path) -> Result<(), CatalogMigrationError> {
    let catalog_directory = app_data_directory.join(CATALOG_DIRECTORY);
    let migration_lock = acquire_migration_lock(&catalog_directory.join(MIGRATION_LOCK_NAME))?;
    if canonical.is_file() {
        validate_catalog(canonical, true)?;
        drop(migration_lock);
        return Ok(());
    }

    let legacy = catalog_directory.join(LEGACY_DATABASE_NAME);
    if !legacy.is_file() {
        drop(migration_lock);
        return Ok(());
    }

    let migration = catalog_directory.join(MIGRATION_DATABASE_NAME);
    remove_sqlite_files(&migration)?;
    let source_writer_lock = migrate_legacy_catalog(&legacy, &migration)?;
    OpenOptions::new().write(true).open(&migration)?.sync_all()?;
    fs::rename(&migration, canonical)?;
    drop(source_writer_lock);
    drop(migration_lock);
    Ok(())
}

fn acquire_migration_lock(path: &Path) -> Result<File, CatalogMigrationError> {
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        match lock.try_lock_exclusive() {
            Ok(()) => return Ok(lock),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(RETRY_DELAY);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(CatalogMigrationError::LockTimeout);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn migrate_legacy_catalog(legacy: &Path, migration: &Path) -> Result<Connection, CatalogMigrationError> {
    let writer_lock = Connection::open_with_flags(legacy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    writer_lock.busy_timeout(LOCK_TIMEOUT)?;
    writer_lock.execute_batch("BEGIN IMMEDIATE")?;

    let source = Connection::open_with_flags(legacy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    sqlite_quick_check(&source)?;
    let mut destination = Connection::open(migration)?;
    {
        let backup = Backup::new(&source, &mut destination)?;
        let deadline = Instant::now() + BACKUP_TIMEOUT;
        loop {
            match backup.step(BACKUP_PAGES_PER_STEP)? {
                StepResult::Done => break,
                StepResult::More => {}
                StepResult::Busy | StepResult::Locked if Instant::now() < deadline => {
                    thread::sleep(RETRY_DELAY);
                }
                StepResult::Busy | StepResult::Locked => {
                    return Err(CatalogMigrationError::BackupTimeout);
                }
                _ => return Err(CatalogMigrationError::UnsupportedBackupState),
            }
        }
    }
    drop(destination);
    drop(source);
    force_rollback_journal(migration)?;
    validate_catalog(migration, false)?;
    Ok(writer_lock)
}

fn force_rollback_journal(database_path: &Path) -> Result<(), CatalogMigrationError> {
    let connection = Connection::open(database_path)?;
    let journal_mode =
        connection.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get::<_, String>(0))?;
    if journal_mode.eq_ignore_ascii_case("delete") {
        Ok(())
    } else {
        Err(CatalogMigrationError::Integrity(format!(
            "temporary catalogue journal mode remained {journal_mode}"
        )))
    }
}

fn validate_catalog(database_path: &Path, enable_wal: bool) -> Result<(), CatalogMigrationError> {
    let store = CatalogStore::open(&CatalogStoreConfig {
        database_path: database_path.to_owned(),
        enable_wal,
        enable_fts5: true,
    })?;
    store.quick_check()?;
    Ok(())
}

fn sqlite_quick_check(connection: &Connection) -> Result<(), CatalogMigrationError> {
    let result = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))?;
    if result == "ok" {
        Ok(())
    } else {
        Err(CatalogMigrationError::Integrity(result))
    }
}

fn remove_sqlite_files(database_path: &Path) -> Result<(), io::Error> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let candidate = path_with_suffix(database_path, suffix);
        match fs::remove_file(candidate) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = OsString::from(path.as_os_str());
    value.push(suffix);
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use catalog_store::{AssetLocationRecord, AssetRecord, CatalogStore, CatalogStoreConfig, RootRecord};
    use rusqlite::{Connection, params};
    use tempfile::tempdir;
    use uuid::Uuid;

    use super::{canonical_catalog_path, path_with_suffix, prepare_catalog_database};

    #[test]
    fn migrates_legacy_wal_catalogue_without_losing_user_state() -> Result<(), Box<dyn std::error::Error>> {
        let app_data = tempdir()?;
        let catalog_directory = app_data.path().join("catalog");
        let library_directory = app_data.path().join("library");
        fs::create_dir_all(&catalog_directory)?;
        fs::create_dir_all(&library_directory)?;
        let legacy = catalog_directory.join("atlas.sqlite3");
        let root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();
        let operation_id = Uuid::new_v4();
        {
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(legacy.clone()))?;
            store.upsert_root(&RootRecord {
                id: root_id,
                path: library_directory,
                volume_id: None,
                created_at: 1,
            })?;
            store.upsert_asset(&AssetRecord {
                id: asset_id,
                content_hash: None,
                media_type: "image/png".to_owned(),
                width: Some(32),
                height: Some(24),
                captured_at: None,
                rating: 1,
                favorite: false,
                label: None,
                missing: false,
                geometry_revision: 0,
                created_at: 1,
                updated_at: 1,
            })?;
            store.upsert_asset_location(&AssetLocationRecord {
                asset_id,
                root_id,
                relative_path: PathBuf::from("fixture.png"),
                file_id: None,
                byte_size: 128,
                modified_at: 1,
                last_seen_at: 2,
            })?;
            store.set_asset_note(asset_id, "Note migrée")?;
        }

        let legacy_writer = Connection::open(&legacy)?;
        legacy_writer.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")?;
        legacy_writer.execute(
            "UPDATE assets SET rating = 5, favorite = 1, label = 'yellow', updated_at = 2 WHERE id = ?1",
            [asset_id],
        )?;
        legacy_writer.execute(
            "INSERT INTO rename_operations (
               operation_id, root_id, operation_kind, parent_operation_id,
               plan_hash, analysis_hash, state, entry_count,
               revision, failure_code, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, 'forward', NULL, ?3, ?4, 'completed', 1, 4, NULL, 10, 11)",
            params![operation_id, root_id, vec![0x11_u8; 32], vec![0x22_u8; 32]],
        )?;
        legacy_writer.execute(
            "INSERT INTO rename_entries (
               operation_id, entry_index, publish_order, asset_id, location_id,
               source_path_key, target_path_key, staging_path_key, source_file_id_key,
               source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
               transition_kind, depends_on_location_id, cycle_ordinal, state,
               post_file_id_key, post_byte_size, post_modified_at_seconds,
               post_modified_at_nanoseconds, failure_code, updated_at_ms
             ) VALUES (
               ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04',
               128, 1, 0, 'rename', NULL, NULL, 'completed', X'05', 128, 1, 0, NULL, 11
             )",
            params![operation_id, asset_id, Uuid::new_v4()],
        )?;
        assert!(path_with_suffix(&legacy, "-wal").is_file());

        let owner = prepare_catalog_database(app_data.path())?;
        let canonical = owner.database_path().to_owned();
        assert_eq!(canonical, canonical_catalog_path(app_data.path()).canonicalize()?);
        assert!(legacy.is_file());
        let migrated = CatalogStore::open(&CatalogStoreConfig::local_default(canonical.clone()))?;
        assert_eq!(migrated.asset_note(asset_id)?.as_deref(), Some("Note migrée"));
        let page = migrated.list_browse_assets(root_id, 0, 10)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].rating, 5);
        assert!(page.assets[0].favorite);
        assert_eq!(page.assets[0].label.as_deref(), Some("yellow"));
        assert_eq!(
            migrated
                .list_user_rename_operations(root_id, None, 10)?
                .operations
                .len(),
            1
        );
        migrated.quick_check()?;
        drop(migrated);
        drop(legacy_writer);

        drop(owner);
        assert_eq!(
            prepare_catalog_database(app_data.path())?.database_path(),
            canonical
        );
        Ok(())
    }

    #[test]
    fn corrupt_legacy_catalogue_never_publishes_an_empty_canonical_database()
    -> Result<(), Box<dyn std::error::Error>> {
        let app_data = tempdir()?;
        let catalog_directory = app_data.path().join("catalog");
        fs::create_dir_all(&catalog_directory)?;
        let legacy = catalog_directory.join("atlas.sqlite3");
        let legacy_bytes = b"not a sqlite database";
        fs::write(&legacy, legacy_bytes)?;

        assert!(prepare_catalog_database(app_data.path()).is_err());
        assert_eq!(fs::read(legacy)?, legacy_bytes);
        assert!(!canonical_catalog_path(app_data.path()).exists());
        Ok(())
    }
}
