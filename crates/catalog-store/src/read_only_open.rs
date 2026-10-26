//! Read-only access for a runtime that does not own the catalogue, such as the v2 preview reading the V1 catalogue
//! (phase 1, lot P1.6). It never writes: no migration, no ownership lease, no journal-mode change, and the
//! connection is `query_only`, so a write statement fails instead of reaching the file.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::{
    CatalogError, CatalogStore, schema::BUSY_TIMEOUT, schema::CURRENT_SCHEMA_VERSION,
    schema::FTS5_MIGRATION_VERSION, schema::configure_connection, schema::current_schema_version,
    schema::migrations_are_complete, viewer_session,
};

impl CatalogStore {
    /// Opens an existing, fully migrated catalogue without writing to it.
    ///
    /// The file must already exist and carry exactly this build's schema: an older catalogue needs the owning
    /// application to migrate it first, and a newer one is refused as by [`CatalogStore::open`]. The owner may keep
    /// writing while this connection reads; `SQLite` WAL readers see its committed state.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Sqlite`] when the file is missing or unreadable,
    /// [`CatalogError::UnsupportedSchemaVersion`] for a newer schema and
    /// [`CatalogError::ReadOnlyCatalogNotCurrent`] for an older or incomplete one.
    pub fn open_read_only(database_path: &Path) -> Result<Self, CatalogError> {
        let connection = Connection::open_with_flags(
            database_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "query_only", true)?;
        let fts5_enabled = fts5_migration_applied(&connection)?;
        if !migrations_are_complete(&connection, fts5_enabled)? {
            let found = if has_migration_table(&connection)? {
                current_schema_version(&connection)?
            } else {
                0
            };
            return Err(CatalogError::ReadOnlyCatalogNotCurrent {
                found,
                expected: CURRENT_SCHEMA_VERSION,
            });
        }
        // Connection-local settings and SQL functions only: the journal mode is left to the owner.
        configure_connection(&connection, false)?;
        Ok(Self {
            connection,
            fts5_enabled,
            viewer_session_cache: viewer_session::ValidationCache::default(),
        })
    }

    /// Counts the library sources (roots) recorded in the catalogue.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or the stored count is negative.
    pub fn library_root_count(&self) -> Result<u64, CatalogError> {
        let count = self
            .connection
            .query_row("SELECT COUNT(*) FROM roots", [], |row| row.get::<_, i64>(0))?;
        u64::try_from(count).map_err(|_| CatalogError::IntegerOverflow {
            field: "library root count",
        })
    }
}

fn has_migration_table(connection: &Connection) -> Result<bool, CatalogError> {
    let exists = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations')",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(exists != 0)
}

fn fts5_migration_applied(connection: &Connection) -> Result<bool, CatalogError> {
    if !has_migration_table(connection)? {
        return Ok(false);
    }
    let applied = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        [FTS5_MIGRATION_VERSION],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(applied != 0)
}
