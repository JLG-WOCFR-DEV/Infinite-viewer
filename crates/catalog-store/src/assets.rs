//! Library roots, assets and their locations, classifications and notes.

use std::collections::HashSet;
use std::path::PathBuf;

use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKind};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, search::bump_source_search_revision,
    search::upsert_search_note_in_transaction, storage::bool_as_integer, storage::native_root_storage_key,
    storage::path_to_database_text, storage::sqlite_integer, storage::sqlite_usize,
};

pub const MAX_ASSET_NOTE_CHARS: usize = 8_192;
pub const USER_NOTE_NAMESPACE: &str = "user";
pub const USER_NOTE_KEY: &str = "note";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRecord {
    pub id: Uuid,
    pub path: PathBuf,
    pub volume_id: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentLibraryRoot {
    pub id: Uuid,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRootSummary {
    pub id: Uuid,
    pub path: PathBuf,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRecord {
    pub id: Uuid,
    pub content_hash: Option<String>,
    pub media_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub captured_at: Option<i64>,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
    pub missing: bool,
    pub geometry_revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetLocationRecord {
    pub asset_id: Uuid,
    pub root_id: Uuid,
    pub relative_path: PathBuf,
    pub file_id: Option<String>,
    pub byte_size: u64,
    pub modified_at: i64,
    pub last_seen_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNativeLocation {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub root_id: Uuid,
    pub path: PathBuf,
    pub expected_file_id_key: Option<NativeFileIdKey>,
    pub expected_byte_size: u64,
    pub expected_modified_at_ms: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetClassificationUpdate {
    pub asset_id: Uuid,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
}

impl CatalogStore {
    /// Inserts or updates a library root.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` write fails.
    pub fn upsert_root(&self, root: &RootRecord) -> Result<(), CatalogError> {
        let path_key = NativePathKey::from_absolute_path(&root.path)?;
        let path_display = path_key.display_lossy();
        self.connection.execute(
            "INSERT INTO roots (id, path, path_key, path_display, path_key_verified, volume_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               path = excluded.path,
               path_key = excluded.path_key,
               path_display = excluded.path_display,
               path_key_verified = excluded.path_key_verified,
               volume_id = excluded.volume_id",
            params![
                root.id,
                native_root_storage_key(root.id),
                path_key.as_blob(),
                path_display,
                1_i64,
                root.volume_id,
                root.created_at
            ],
        )?;
        Ok(())
    }

    /// Inserts or updates an asset record.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid rating or integer range, or when the `SQLite` write fails.
    pub fn upsert_asset(&self, asset: &AssetRecord) -> Result<(), CatalogError> {
        if asset.rating > 5 {
            return Err(CatalogError::InvalidRating(asset.rating));
        }

        let geometry_revision = sqlite_integer(asset.geometry_revision, "geometry_revision")?;

        self.connection.execute(
            "INSERT INTO assets (
               id, content_hash, media_type, width, height, captured_at,
               rating, favorite, label, missing, geometry_revision, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
               content_hash = excluded.content_hash,
               media_type = excluded.media_type,
               width = excluded.width,
               height = excluded.height,
               captured_at = excluded.captured_at,
               rating = excluded.rating,
               favorite = excluded.favorite,
               label = excluded.label,
               missing = excluded.missing,
               geometry_revision = excluded.geometry_revision,
               updated_at = excluded.updated_at",
            params![
                asset.id,
                asset.content_hash,
                asset.media_type,
                asset.width.map(i64::from),
                asset.height.map(i64::from),
                asset.captured_at,
                i64::from(asset.rating),
                bool_as_integer(asset.favorite),
                asset.label,
                bool_as_integer(asset.missing),
                geometry_revision,
                asset.created_at,
                asset.updated_at
            ],
        )?;
        Ok(())
    }

    /// Updates rating, favorite, and label fields for one asset.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid rating or when the `SQLite` update fails.
    pub fn update_asset_classification(
        &self,
        asset_id: Uuid,
        rating: u8,
        favorite: bool,
        label: Option<&str>,
        updated_at: i64,
    ) -> Result<bool, CatalogError> {
        if rating > 5 {
            return Err(CatalogError::InvalidRating(rating));
        }
        let updated = self.connection.execute(
            "UPDATE assets
             SET rating = ?2,
                 favorite = ?3,
                 label = ?4,
                 updated_at = ?5
             WHERE id = ?1",
            params![
                asset_id,
                i64::from(rating),
                bool_as_integer(favorite),
                label,
                updated_at,
            ],
        )?;
        Ok(updated > 0)
    }

    /// Marks an asset missing or present again after a reversible file-manager action.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` write fails.
    pub fn set_asset_missing(
        &self,
        asset_id: Uuid,
        missing: bool,
        updated_at: i64,
    ) -> Result<bool, CatalogError> {
        let updated = self.connection.execute(
            "UPDATE assets
             SET missing = ?2,
                 updated_at = ?3
             WHERE id = ?1",
            params![asset_id, bool_as_integer(missing), updated_at],
        )?;
        Ok(updated > 0)
    }

    /// Writes a Unicode user note and indexes it in `FTS5` in one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::AssetNotFound`] when the asset is missing,
    /// [`CatalogError::AssetNoteTooLong`] when the note exceeds the durable bound, or another
    /// catalogue error when the transaction fails.
    pub fn set_asset_note(&mut self, asset_id: Uuid, note: &str) -> Result<(), CatalogError> {
        if note.chars().count() > MAX_ASSET_NOTE_CHARS {
            return Err(CatalogError::AssetNoteTooLong);
        }
        if !self.asset_exists(asset_id)? {
            return Err(CatalogError::AssetNotFound(asset_id));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if note.is_empty() {
            transaction.execute(
                "DELETE FROM asset_metadata
                 WHERE asset_id = ?1 AND namespace = ?2 AND key = ?3",
                params![asset_id, USER_NOTE_NAMESPACE, USER_NOTE_KEY],
            )?;
        } else {
            transaction.execute(
                "INSERT INTO asset_metadata (asset_id, namespace, key, value_json)
                 VALUES (?1, ?2, ?3, json_quote(?4))
                 ON CONFLICT(asset_id, namespace, key) DO UPDATE SET
                   value_json = excluded.value_json",
                params![asset_id, USER_NOTE_NAMESPACE, USER_NOTE_KEY, note],
            )?;
        }
        if self.fts5_enabled {
            upsert_search_note_in_transaction(&transaction, asset_id, note)?;
        }
        bump_source_search_revision(&transaction, asset_id)?;
        transaction.commit()?;
        Ok(())
    }

    /// Reads the Unicode user note attached to an asset.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::AssetNotFound`] when the asset is missing, or another catalogue
    /// error when the `SQLite` query fails.
    pub fn asset_note(&self, asset_id: Uuid) -> Result<Option<String>, CatalogError> {
        if !self.asset_exists(asset_id)? {
            return Err(CatalogError::AssetNotFound(asset_id));
        }
        let note = self
            .connection
            .query_row(
                "SELECT json_extract(value_json, '$')
                 FROM asset_metadata
                 WHERE asset_id = ?1 AND namespace = ?2 AND key = ?3",
                params![asset_id, USER_NOTE_NAMESPACE, USER_NOTE_KEY],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(note.filter(|value| !value.is_empty()))
    }

    /// Atomically updates classification fields for a batch of assets.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid ratings, duplicate or missing assets, or a failed `SQLite`
    /// transaction.
    pub fn update_asset_classifications(
        &mut self,
        updates: &[AssetClassificationUpdate],
        updated_at: i64,
    ) -> Result<usize, CatalogError> {
        let mut asset_ids = HashSet::with_capacity(updates.len());
        for update in updates {
            if update.rating > 5 {
                return Err(CatalogError::InvalidRating(update.rating));
            }
            if !asset_ids.insert(update.asset_id) {
                return Err(CatalogError::DuplicateAssetMutation(update.asset_id));
            }
        }

        let transaction = self.connection.transaction()?;
        let mut updated_count = 0;
        for update in updates {
            let rows_updated = transaction.execute(
                "UPDATE assets
                 SET rating = ?2,
                     favorite = ?3,
                     label = ?4,
                     updated_at = ?5
                 WHERE id = ?1",
                params![
                    update.asset_id,
                    i64::from(update.rating),
                    bool_as_integer(update.favorite),
                    update.label.as_deref(),
                    updated_at,
                ],
            )?;
            if rows_updated == 0 {
                return Err(CatalogError::AssetNotFound(update.asset_id));
            }
            updated_count += rows_updated;
        }
        transaction.commit()?;
        Ok(updated_count)
    }

    /// Inserts or updates an asset location.
    ///
    /// # Errors
    ///
    /// Returns an error when the byte size exceeds `SQLite`'s range or the write fails.
    pub fn upsert_asset_location(&self, location: &AssetLocationRecord) -> Result<(), CatalogError> {
        let byte_size = sqlite_integer(location.byte_size, "byte_size")?;
        let relative_path_key = NativePathKey::from_relative_path(&location.relative_path)?;
        let relative_path_display = relative_path_key.display_lossy();

        self.connection.execute(
            "INSERT INTO asset_locations (
               location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
               file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
               asset_id_search
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, 1, ?8, ?9, ?10, ?11)
             ON CONFLICT(root_id, relative_path_key) WHERE relative_path_key IS NOT NULL DO UPDATE SET
               asset_id = excluded.asset_id,
               relative_path_key = excluded.relative_path_key,
               relative_path_display = excluded.relative_path_display,
               file_id = excluded.file_id,
               path_key_verified = excluded.path_key_verified,
               byte_size = excluded.byte_size,
               modified_at = excluded.modified_at,
               modified_at_seconds = NULL,
               modified_at_nanoseconds = NULL,
               last_seen_at = excluded.last_seen_at,
               asset_id_search = excluded.asset_id_search, file_action_missing = 0",
            params![
                Uuid::new_v4(),
                location.asset_id,
                location.root_id,
                path_to_database_text(&location.relative_path),
                relative_path_key.as_blob(),
                relative_path_display,
                location.file_id,
                byte_size,
                location.modified_at,
                location.last_seen_at,
                location.asset_id.to_string(),
            ],
        )?;
        Ok(())
    }

    /// Loads the most recently completed library root using its verified native path key.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or the stored native root key is malformed.
    pub fn most_recent_library_root(&self) -> Result<Option<RecentLibraryRoot>, CatalogError> {
        Ok(self
            .recent_library_roots(1)?
            .into_iter()
            .next()
            .map(|root| RecentLibraryRoot {
                id: root.id,
                path: root.path,
            }))
    }

    /// Lists recently completed library roots using verified native path keys.
    ///
    /// Results are ordered by scan completion recency and include the current number of verified browse
    /// locations. A zero limit returns an empty list.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails, a count cannot be represented, or a stored native root
    /// key is malformed.
    pub fn recent_library_roots(&self, limit: usize) -> Result<Vec<LibraryRootSummary>, CatalogError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let query_limit = sqlite_usize(limit, "recent library limit")?;
        let mut statement = self.connection.prepare_cached(
            "SELECT
               roots.id,
               roots.path_key,
               (
                 SELECT COUNT(*)
                 FROM asset_locations locations
                 WHERE locations.root_id = roots.id
                   AND locations.path_key_verified = 1
               ) AS total
             FROM root_scan_state state
             JOIN roots ON roots.id = state.root_id
             WHERE roots.path_key_verified = 1 AND roots.path_key IS NOT NULL
             ORDER BY state.last_scan_completed_at DESC, roots.created_at DESC, roots.id DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([query_limit], |row| {
            Ok((
                row.get::<_, Uuid>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut roots = Vec::new();
        for row in rows {
            let (id, path_key, total) = row?;
            let path_key = NativePathKey::from_blob(path_key)?;
            if path_key.kind() != NativePathKind::Absolute {
                return Err(CatalogError::MalformedRecentLibraryRoot);
            }
            roots.push(LibraryRootSummary {
                id,
                path: path_key.to_path_buf()?,
                total: usize::try_from(total).map_err(|_| CatalogError::IntegerOverflow {
                    field: "recent library total",
                })?,
            });
        }
        Ok(roots)
    }

    /// Resolves an opaque location capability to a current-platform native path inside Rust.
    ///
    /// The lookup verifies `(asset_id, location_key)` ownership and requires both persisted native
    /// path keys to be verified. Neither key nor the resolved path is serializable by this API.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::AssetLocationNotFound`] for an unknown, mismatched, or unresolved
    /// capability, and a native-key error for malformed durable data or another platform.
    pub fn resolve_native_location(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
    ) -> Result<ResolvedNativeLocation, CatalogError> {
        let row = self
            .connection
            .query_row(
                "SELECT roots.path_key, locations.relative_path_key, locations.file_id_key,
                        locations.byte_size, locations.modified_at, locations.root_id,
                        assets.width, assets.height
                 FROM asset_locations AS locations
                 JOIN roots ON roots.id = locations.root_id
                 JOIN assets ON assets.id = locations.asset_id
                 WHERE locations.location_id = ?1
                   AND locations.asset_id = ?2
                   AND locations.path_key_verified = 1
                   AND roots.path_key_verified = 1",
                params![location_key, asset_id],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, Uuid>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, Option<i64>>(7)?,
                    ))
                },
            )
            .optional()?
            .ok_or(CatalogError::AssetLocationNotFound)?;
        let root_key = NativePathKey::from_blob(row.0)?;
        let relative_key = NativePathKey::from_blob(row.1)?;
        if root_key.kind() != NativePathKind::Absolute || relative_key.kind() != NativePathKind::Relative {
            return Err(CatalogError::AssetLocationNotFound);
        }
        let root_path = root_key.to_path_buf()?;
        let relative_path = relative_key.to_path_buf()?;
        let expected_file_id_key = row.2.as_deref().map(NativeFileIdKey::try_from_blob).transpose()?;
        Ok(ResolvedNativeLocation {
            asset_id,
            location_key,
            root_id: row.5,
            path: root_path.join(relative_path),
            expected_file_id_key,
            expected_byte_size: u64::try_from(row.3).map_err(|_| CatalogError::IntegerOverflow {
                field: "location byte size",
            })?,
            expected_modified_at_ms: row.4,
            width: row
                .6
                .map(|value| {
                    u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field: "asset width" })
                })
                .transpose()?,
            height: row
                .7
                .map(|value| {
                    u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow {
                        field: "asset height",
                    })
                })
                .transpose()?,
        })
    }

    /// Counts assets in the catalogue.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` query fails or the stored count is negative.
    pub fn asset_count(&self) -> Result<u64, CatalogError> {
        let count = self
            .connection
            .query_row("SELECT COUNT(*) FROM assets", [], |row| row.get::<_, i64>(0))?;
        u64::try_from(count).map_err(|_| CatalogError::IntegerOverflow { field: "asset count" })
    }

    pub(crate) fn asset_dimensions(&self, asset_id: Uuid) -> Result<(u32, u32), CatalogError> {
        let dimensions = self
            .connection
            .query_row(
                "SELECT width, height FROM assets WHERE id = ?1",
                [asset_id],
                |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .optional()?
            .ok_or(CatalogError::AssetNotFound(asset_id))?;
        let (Some(width), Some(height)) = dimensions else {
            return Err(CatalogError::MissingAssetDimensions(asset_id));
        };
        let width = u32::try_from(width).map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
        let height = u32::try_from(height).map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
        if width == 0 || height == 0 {
            return Err(CatalogError::MissingAssetDimensions(asset_id));
        }
        Ok((width, height))
    }

    /// Checks whether an asset identifier exists.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the `SQLite` query fails.
    pub fn asset_exists(&self, asset_id: Uuid) -> Result<bool, CatalogError> {
        let exists = self
            .connection
            .query_row("SELECT 1 FROM assets WHERE id = ?1 LIMIT 1", [asset_id], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?
            .is_some();
        Ok(exists)
    }
}
