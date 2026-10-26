//! Preview cache entries and their validity.

use std::path::{Path, PathBuf};

use atlas_native_file_id::NativeFileIdKey;
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{CatalogError, CatalogStore, storage::path_to_database_text, storage::sqlite_integer};

/// Decoder generation stored in preview cache paths. Entries from an older generation stay on disk
/// until ordinary maintenance evicts them, and every preview lookup refuses them.
pub const PREVIEW_DECODER_REVISION: u32 = 2;
pub const PREVIEW_DECODER_PATH_MARK: &str = "/decoder-2/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntryRecord {
    pub cache_key: String,
    pub asset_id: Uuid,
    pub representation: String,
    pub lod: u32,
    pub geometry_revision: u64,
    pub color_space: String,
    pub relative_path: PathBuf,
    pub byte_size: u64,
    pub source_location_key: Option<Uuid>,
    pub source_file_id_key: Option<NativeFileIdKey>,
    pub source_byte_size: Option<u64>,
    pub source_modified_at_ms: Option<i64>,
    pub last_accessed_at: i64,
    pub created_at: i64,
}

impl CatalogStore {
    /// Inserts or refreshes a cache-entry record.
    ///
    /// # Errors
    ///
    /// Returns an error when an unsigned value exceeds `SQLite`'s range or the write fails.
    pub fn upsert_cache_entry(&self, entry: &CacheEntryRecord) -> Result<(), CatalogError> {
        self.connection.execute(
            "INSERT INTO cache_entries (
               cache_key, asset_id, representation, lod, geometry_revision, color_space,
               relative_path, byte_size, source_location_id, source_file_id_key,
               source_byte_size, source_modified_at, last_accessed_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(cache_key) DO UPDATE SET
               relative_path = excluded.relative_path,
               byte_size = excluded.byte_size,
               source_location_id = excluded.source_location_id,
               source_file_id_key = excluded.source_file_id_key,
               source_byte_size = excluded.source_byte_size,
               source_modified_at = excluded.source_modified_at,
               last_accessed_at = excluded.last_accessed_at",
            params![
                entry.cache_key,
                entry.asset_id,
                entry.representation,
                i64::from(entry.lod),
                sqlite_integer(entry.geometry_revision, "cache geometry revision")?,
                entry.color_space,
                path_to_database_text(&entry.relative_path),
                sqlite_integer(entry.byte_size, "cache byte size")?,
                entry.source_location_key,
                entry.source_file_id_key.as_ref().map(NativeFileIdKey::as_blob),
                entry
                    .source_byte_size
                    .map(|value| sqlite_integer(value, "cache source byte size"))
                    .transpose()?,
                entry.source_modified_at_ms,
                entry.last_accessed_at,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    /// Counts persisted cache-entry rows.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn cache_entry_count(&self) -> Result<i64, CatalogError> {
        self.connection
            .query_row("SELECT COUNT(*) FROM cache_entries", [], |row| row.get(0))
            .map_err(CatalogError::from)
    }

    /// Finds the most recently accessed path for an exact cache representation.
    ///
    /// # Errors
    ///
    /// Returns an error when the geometry revision exceeds `SQLite`'s range or the query fails.
    pub fn cache_entry_path(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        representation: &str,
        lod: u32,
        geometry_revision: u64,
    ) -> Result<Option<PathBuf>, CatalogError> {
        let geometry_revision = sqlite_integer(geometry_revision, "cache geometry revision")?;
        self.connection
            .query_row(
                "SELECT cache.relative_path
                 FROM cache_entries cache
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND location.location_id = ?2
                   AND location.asset_id = cache.asset_id
                   AND cache.representation = ?3
                   AND cache.lod = ?4
                   AND cache.geometry_revision = ?5
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY cache.last_accessed_at DESC
                 LIMIT 1",
                params![
                    asset_id,
                    location_key,
                    representation,
                    i64::from(lod),
                    geometry_revision,
                ],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map(|path| path.map(PathBuf::from))
            .map_err(CatalogError::from)
    }

    /// Highest current preview at or below `max_lod`, preferring 640 over 160.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails.
    pub fn current_preview_relative_path(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        max_lod: u32,
    ) -> Result<Option<PathBuf>, CatalogError> {
        self.connection
            .query_row(
                "SELECT cache.relative_path
                 FROM cache_entries cache
                 JOIN assets ON assets.id = cache.asset_id
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND location.location_id = ?2
                   AND location.asset_id = cache.asset_id
                   AND cache.representation = 'preview'
                   AND cache.lod > 0
                   AND cache.lod <= ?3
                   AND cache.geometry_revision = assets.geometry_revision
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY cache.lod DESC, cache.last_accessed_at DESC
                 LIMIT 1",
                params![asset_id, location_key, i64::from(max_lod)],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map(|path| path.map(PathBuf::from))
            .map_err(CatalogError::from)
    }

    /// Lists cache entries from least to most recently accessed.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or a stored unsigned value is malformed.
    pub fn list_cache_entries_lru(
        &self,
        representation: &str,
    ) -> Result<Vec<CacheEntryRecord>, CatalogError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT cache_key, asset_id, representation, lod, geometry_revision, color_space,
                    relative_path, byte_size, last_accessed_at, created_at,
                    source_location_id, source_file_id_key, source_byte_size, source_modified_at
             FROM cache_entries
             WHERE representation = ?1
             ORDER BY last_accessed_at ASC, created_at ASC, cache_key ASC",
        )?;
        let rows = statement.query_map([representation], |row| {
            let geometry_revision = row.get::<_, i64>(4)?;
            let byte_size = row.get::<_, i64>(7)?;
            let source_byte_size = row.get::<_, Option<i64>>(12)?;
            Ok(CacheEntryRecord {
                cache_key: row.get(0)?,
                asset_id: row.get(1)?,
                representation: row.get(2)?,
                lod: row.get(3)?,
                geometry_revision: u64::try_from(geometry_revision)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(4, geometry_revision))?,
                color_space: row.get(5)?,
                relative_path: PathBuf::from(row.get::<_, String>(6)?),
                byte_size: u64::try_from(byte_size)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(7, byte_size))?,
                last_accessed_at: row.get(8)?,
                created_at: row.get(9)?,
                source_location_key: row.get(10)?,
                source_file_id_key: row
                    .get::<_, Option<Vec<u8>>>(11)?
                    .as_deref()
                    .map(NativeFileIdKey::try_from_blob)
                    .transpose()
                    .map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            11,
                            rusqlite::types::Type::Blob,
                            Box::new(error),
                        )
                    })?,
                source_byte_size: source_byte_size
                    .map(|value| {
                        u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(12, value))
                    })
                    .transpose()?,
                source_modified_at_ms: row.get(13)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CatalogError::from)
    }

    /// Removes a cache record by its stable cache key.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` delete fails.
    pub fn remove_cache_entry_by_key(&self, cache_key: &str) -> Result<bool, CatalogError> {
        Ok(self
            .connection
            .execute("DELETE FROM cache_entries WHERE cache_key = ?1", [cache_key])?
            > 0)
    }

    /// Checks whether a cache record matches the asset's current geometry revision.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` query fails.
    pub fn cache_entry_is_current(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        representation: &str,
        relative_path: &Path,
    ) -> Result<bool, CatalogError> {
        let found = self
            .connection
            .query_row(
                "SELECT 1
                 FROM cache_entries cache
                 JOIN assets ON assets.id = cache.asset_id
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND cache.representation = ?2
                   AND cache.relative_path = ?3
                   AND cache.geometry_revision = assets.geometry_revision
                   AND location.location_id = ?4
                   AND location.asset_id = cache.asset_id
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                 LIMIT 1",
                params![
                    asset_id,
                    representation,
                    path_to_database_text(relative_path),
                    location_key,
                ],
                |_row| Ok(()),
            )
            .optional()?
            .is_some();
        Ok(found)
    }

    /// Updates the last-accessed timestamp of a cache record.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` update fails.
    pub fn touch_cache_entry(
        &self,
        asset_id: Uuid,
        representation: &str,
        relative_path: &Path,
        accessed_at: i64,
    ) -> Result<bool, CatalogError> {
        let updated = self.connection.execute(
            "UPDATE cache_entries
             SET last_accessed_at = ?4
             WHERE asset_id = ?1
               AND representation = ?2
               AND relative_path = ?3",
            params![
                asset_id,
                representation,
                path_to_database_text(relative_path),
                accessed_at,
            ],
        )?;
        Ok(updated > 0)
    }

    /// Removes an asset's cache record for a representation and path.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` delete fails.
    pub fn remove_cache_entry(
        &self,
        asset_id: Uuid,
        representation: &str,
        relative_path: &Path,
    ) -> Result<bool, CatalogError> {
        let removed = self.connection.execute(
            "DELETE FROM cache_entries
             WHERE asset_id = ?1
               AND representation = ?2
               AND relative_path = ?3",
            params![asset_id, representation, path_to_database_text(relative_path)],
        )?;
        Ok(removed > 0)
    }
}
