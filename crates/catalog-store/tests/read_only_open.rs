//! `CatalogStore::open_read_only`: a second runtime reads the catalogue another one owns without writing to it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use atlas_catalog_store::{AssetRecord, CatalogError, CatalogStore, CatalogStoreConfig, RootRecord};
use rusqlite::Connection;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn asset(id: u128) -> AssetRecord {
    AssetRecord {
        id: Uuid::from_u128(id),
        content_hash: None,
        media_type: "image/jpeg".to_owned(),
        width: Some(4000),
        height: Some(3000),
        captured_at: None,
        rating: 0,
        favorite: false,
        label: None,
        missing: false,
        geometry_revision: 0,
        created_at: 1,
        updated_at: 1,
    }
}

/// An owned, migrated catalogue with two sources and three assets, closed again.
fn seeded_catalog(directory: &Path) -> Result<PathBuf, CatalogError> {
    let path = directory.join("catalog").join("infinite-viewer.sqlite3");
    let store = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
    for (id, name) in [(1, "Voyages"), (2, "Studio")] {
        store.upsert_root(&RootRecord {
            id: Uuid::from_u128(id),
            path: directory.join("library").join(name),
            volume_id: None,
            created_at: 1,
        })?;
    }
    for id in 10..13 {
        store.upsert_asset(&asset(id))?;
    }
    Ok(path)
}

/// Name and bytes of every file in the catalogue directory.
fn directory_state(directory: &Path) -> std::io::Result<BTreeMap<String, Vec<u8>>> {
    let mut state = BTreeMap::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        state.insert(
            entry.file_name().to_string_lossy().into_owned(),
            fs::read(entry.path())?,
        );
    }
    Ok(state)
}

/// The database file keeps every byte. A WAL reader needs the shared-memory index, so `SQLite` creates `-shm` and an
/// empty `-wal` when the owner has closed them; a read-only connection cannot remove them, and the owner reuses
/// them on its next open.
#[test]
fn reads_counts_without_changing_the_database() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = seeded_catalog(temporary.path())?;
    let catalog_directory = path.parent().ok_or("catalogue has a parent")?;
    let before = directory_state(catalog_directory)?;

    let reader = CatalogStore::open_read_only(&path)?;
    assert_eq!(reader.asset_count()?, 3);
    assert_eq!(reader.library_root_count()?, 2);
    let owner_version = CatalogStore::open_in_memory(true)?.schema_version()?;
    assert_eq!(reader.schema_version()?, owner_version);
    drop(reader);

    let after = directory_state(catalog_directory)?;
    for (name, bytes) in &before {
        assert!(after.get(name) == Some(bytes), "{name} changed");
    }
    for (name, bytes) in &after {
        if before.contains_key(name) {
            continue;
        }
        match name.rsplit_once('-').map(|(_, suffix)| suffix) {
            Some("wal") => assert!(bytes.is_empty(), "the reader wrote {} WAL bytes", bytes.len()),
            Some("shm") => {}
            _ => return Err(format!("the reader created {name}").into()),
        }
    }

    // The owner opens normally afterwards and sees the same content.
    let owner = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
    assert_eq!(owner.asset_count()?, 3);
    Ok(())
}

#[test]
fn sees_the_owner_commits_and_refuses_to_write() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = seeded_catalog(temporary.path())?;
    let owner = CatalogStore::open(&CatalogStoreConfig::local_default(path.clone()))?;
    let reader = CatalogStore::open_read_only(&path)?;
    owner.upsert_asset(&asset(20))?;
    assert_eq!(reader.asset_count()?, 4, "WAL readers see committed writes");

    let refused = reader.upsert_asset(&asset(21));
    assert!(matches!(refused, Err(CatalogError::Sqlite(_))), "{refused:?}");
    assert_eq!(owner.asset_count()?, 4);
    Ok(())
}

#[test]
fn a_missing_catalogue_is_reported_and_not_created() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = temporary.path().join("catalog").join("infinite-viewer.sqlite3");
    let opened = CatalogStore::open_read_only(&path);
    assert!(matches!(opened, Err(CatalogError::Sqlite(_))));
    assert!(!path.exists());
    assert!(!temporary.path().join("catalog").exists());
    Ok(())
}

#[test]
fn an_older_schema_waits_for_the_owner_to_migrate_it() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = seeded_catalog(temporary.path())?;
    let current = CatalogStore::open_in_memory(true)?.schema_version()?;
    Connection::open(&path)?.execute("DELETE FROM schema_migrations WHERE version = ?1", [current])?;

    match CatalogStore::open_read_only(&path) {
        Err(CatalogError::ReadOnlyCatalogNotCurrent { found, expected }) => {
            assert_eq!((found, expected), (current - 1, current));
        }
        other => return Err(format!("expected an outdated-schema error, got {:?}", other.err()).into()),
    }
    Ok(())
}

#[test]
fn a_newer_schema_is_refused() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = seeded_catalog(temporary.path())?;
    let current = CatalogStore::open_in_memory(true)?.schema_version()?;
    Connection::open(&path)?.execute(
        "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
        [current + 1],
    )?;

    match CatalogStore::open_read_only(&path) {
        Err(CatalogError::UnsupportedSchemaVersion { found, supported }) => {
            assert_eq!((found, supported), (current + 1, current));
        }
        other => return Err(format!("expected a newer-schema error, got {:?}", other.err()).into()),
    }
    Ok(())
}

#[test]
fn a_file_that_is_not_a_catalogue_is_refused() -> TestResult {
    let temporary = tempfile::tempdir()?;
    let path = temporary.path().join("empty.sqlite3");
    Connection::open(&path)?.execute_batch("CREATE TABLE unrelated (id INTEGER)")?;

    match CatalogStore::open_read_only(&path) {
        Err(CatalogError::ReadOnlyCatalogNotCurrent { found, .. }) => assert_eq!(found, 0),
        other => return Err(format!("expected a not-a-catalogue error, got {:?}", other.err()).into()),
    }
    Ok(())
}
