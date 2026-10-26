use super::{CURRENT_SCHEMA_VERSION, CatalogError, CatalogStore, CatalogStoreConfig, apply_migrations};
use rusqlite::Connection;

fn assert_future_catalogue_unchanged(
    enable_fts5: bool,
    missing_known_migration: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("future.sqlite3");
    let mut config = CatalogStoreConfig {
        database_path: path.clone(),
        enable_wal: false,
        enable_fts5,
    };
    {
        let store = CatalogStore::open(&config)?;
        if missing_known_migration {
            store.connection.execute(
                "DELETE FROM schema_migrations WHERE version = ?1",
                [CURRENT_SCHEMA_VERSION],
            )?;
        }
        store.connection.execute(
            "INSERT INTO schema_migrations(version) VALUES (?1)",
            [CURRENT_SCHEMA_VERSION + 1],
        )?;
    }
    let original = std::fs::read(&path)?;
    // A refusal must happen before a journal-mode change or migration repair can write the file.
    config.enable_wal = true;
    let error = CatalogStore::open(&config)
        .err()
        .ok_or("a newer catalogue schema was accepted")?;
    assert_eq!(
        error.to_string(),
        format!(
            "catalog uses newer schema version {}; this application supports at most {CURRENT_SCHEMA_VERSION}",
            CURRENT_SCHEMA_VERSION + 1
        )
    );
    assert_eq!(std::fs::read(&path)?, original);
    let raw = Connection::open(&path)?;
    assert_eq!(
        raw.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))?,
        "delete"
    );
    assert_eq!(
        raw.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
            .get::<_, i64>(0))?,
        CURRENT_SCHEMA_VERSION + 1
    );
    Ok(())
}

#[test]
fn future_schema_is_refused_before_open_configuration() -> Result<(), Box<dyn std::error::Error>> {
    assert_future_catalogue_unchanged(false, false)?;
    assert_future_catalogue_unchanged(true, false)
}

#[test]
fn future_schema_is_refused_even_when_a_known_migration_is_missing() -> Result<(), Box<dyn std::error::Error>>
{
    assert_future_catalogue_unchanged(false, true)?;
    assert_future_catalogue_unchanged(true, true)
}

#[test]
fn future_schema_cannot_enter_the_migration_runner() -> Result<(), CatalogError> {
    let mut store = CatalogStore::open_in_memory(false)?;
    store
        .connection
        .execute("INSERT INTO schema_migrations(version) VALUES (?1)", [i64::MAX])?;
    let result = apply_migrations(&mut store.connection, false);
    assert!(
        result.is_err_and(|error| error.to_string().contains("newer schema version")),
        "the migration runner must reject future formats instead of treating them as complete"
    );
    Ok(())
}
