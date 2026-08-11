use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use atlas_geometry_core::{GeometryEdit, GeometryError, NormalizedRect, PixelSize};
use atlas_library_scanner::{ScanBatch, ScanCompletion, ScanReport, ScannedAsset};
use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKeyError};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
static CATALOG_OPEN_LOCK: Mutex<()> = Mutex::new(());
const CORE_MIGRATION_VERSION: i64 = 1;
const FTS5_MIGRATION_VERSION: i64 = 2;
const BROWSE_MIGRATION_VERSION: i64 = 3;
const SEARCH_JOIN_MIGRATION_VERSION: i64 = 4;
const SEARCH_LAYOUT_MIGRATION_VERSION: i64 = 5;
const SCAN_LEASE_MIGRATION_VERSION: i64 = 6;
const NATIVE_PATH_MIGRATION_VERSION: i64 = 7;
const SNAPSHOT_STAGING_MIGRATION_VERSION: i64 = 8;
#[cfg(test)]
const CURRENT_SCHEMA_VERSION: i64 = SNAPSHOT_STAGING_MIGRATION_VERSION;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogStoreConfig {
    pub database_path: PathBuf,
    pub enable_wal: bool,
    pub enable_fts5: bool,
}

impl CatalogStoreConfig {
    #[must_use]
    pub const fn local_default(database_path: PathBuf) -> Self {
        Self {
            database_path,
            enable_wal: true,
            enable_fts5: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRecord {
    pub id: Uuid,
    pub path: PathBuf,
    pub volume_id: Option<String>,
    pub created_at: i64,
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
pub struct SearchDocument {
    pub asset_id: Uuid,
    pub file_name: String,
    pub path: String,
    pub tags: String,
    pub metadata: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseAssetRecord {
    pub asset_id: Uuid,
    pub root_id: Uuid,
    pub absolute_path: String,
    pub relative_path: String,
    pub file_name: String,
    pub media_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
    pub missing: bool,
    pub geometry_revision: u64,
    pub quarter_turns: u8,
    pub straighten_degrees: f64,
    pub crop: Option<NormalizedRect>,
    pub preview_cache_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePage {
    pub root_id: Uuid,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<BrowseAssetRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchBrowseAssetRecord {
    pub layout_index: usize,
    pub asset: BrowseAssetRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchBrowsePage {
    pub root_id: Uuid,
    pub query: String,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<SearchBrowseAssetRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanApplySummary {
    pub root_id: Uuid,
    pub discovered_count: usize,
    pub issue_count: usize,
    pub removed_location_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanClaim {
    pub recovered_scan_id: Option<Uuid>,
}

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
    pub last_accessed_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetClassificationUpdate {
    pub asset_id: Uuid,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("catalog I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("catalog SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("rating must be between 0 and 5, received {0}")]
    InvalidRating(u8),
    #[error("{field} does not fit into SQLite's signed integer range")]
    IntegerOverflow { field: &'static str },
    #[error("FTS5 search is disabled for this catalogue")]
    Fts5Disabled,
    #[error("invalid asset identifier stored in search index: {0}")]
    InvalidAssetIdentifier(String),
    #[error("SQLite quick_check returned {0}")]
    IntegrityCheckFailed(String),
    #[error("SQLite foreign_key_check returned {0}")]
    ForeignKeyCheckFailed(String),
    #[error("geometry error: {0}")]
    Geometry(#[from] GeometryError),
    #[error("asset {0} does not exist")]
    AssetNotFound(Uuid),
    #[error("asset {0} appears more than once in a batch mutation")]
    DuplicateAssetMutation(Uuid),
    #[error("asset {0} does not have valid pixel dimensions")]
    MissingAssetDimensions(Uuid),
    #[error("catalogue contains a malformed geometry row for asset {0}")]
    MalformedGeometry(Uuid),
    #[error("catalogue native path key is invalid: {0}")]
    NativePath(#[from] NativePathKeyError),
    #[error("scan lease expiry must be later than its claim time")]
    InvalidScanLease,
    #[error("root {root_id} is already scanned by {scan_id} until {lease_expires_at_ms}")]
    ScanAlreadyRunning {
        root_id: Uuid,
        scan_id: Uuid,
        lease_expires_at_ms: i64,
    },
    #[error("scan {scan_id} no longer owns the lease for root {root_id}")]
    ScanLeaseLost { root_id: Uuid, scan_id: Uuid },
}

impl CatalogError {
    /// Reports whether a catalogue operation only missed its write window because another writer
    /// still owns the `SQLite` lock.
    #[must_use]
    pub fn is_busy_or_locked(&self) -> bool {
        matches!(
            self,
            Self::Sqlite(error)
                if matches!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
                )
        )
    }
}

pub struct CatalogStore {
    connection: Connection,
    fts5_enabled: bool,
}

impl CatalogStore {
    /// Opens or creates a file-backed catalogue and applies its migrations.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the parent directory, `SQLite` connection, configuration, or a
    /// migration cannot be completed.
    pub fn open(config: &CatalogStoreConfig) -> Result<Self, CatalogError> {
        let _open_guard = CATALOG_OPEN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_parent_directory(&config.database_path)?;

        let mut connection = Connection::open(&config.database_path)?;
        configure_connection(&connection, config.enable_wal)?;
        apply_migrations(&mut connection, config.enable_fts5)?;

        Ok(Self {
            connection,
            fts5_enabled: config.enable_fts5,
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
        })
    }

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
                path_to_database_text(&root.path),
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
               last_seen_at = excluded.last_seen_at,
               asset_id_search = excluded.asset_id_search",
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

    /// Applies one scanner report atomically to the catalogue.
    ///
    /// # Errors
    ///
    /// Returns an error when a count exceeds `SQLite`'s range or any transaction operation fails.
    pub fn apply_scan_report(&mut self, report: &ScanReport) -> Result<ScanApplySummary, CatalogError> {
        let transaction = self.connection.transaction()?;
        upsert_scan_root_in_transaction(
            &transaction,
            report.root_id,
            &report.root_path_key,
            &report.root_path_display,
            &report.root_path,
            report.started_at_ms,
        )?;

        for scanned in &report.assets {
            upsert_scanned_asset_in_transaction(
                &transaction,
                scanned,
                report.scan_id,
                report.started_at_ms,
                report.completed_at_ms,
            )?;
        }
        if self.fts5_enabled {
            replace_scanned_search_documents_in_transaction(&transaction, &report.assets)?;
        }
        touch_observed_paths_in_transaction(
            &transaction,
            report.root_id,
            report.scan_id,
            &report.observed_paths,
        )?;

        let removed_location_count = if report.reconciliation_safe {
            reconcile_stale_locations_in_transaction(
                &transaction,
                report.root_id,
                report.scan_id,
                report.completed_at_ms,
            )?
        } else {
            0
        };
        transaction.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(root_id) DO UPDATE SET
               last_scan_started_at = excluded.last_scan_started_at,
               last_scan_completed_at = excluded.last_scan_completed_at,
               discovered_count = excluded.discovered_count,
               issue_count = excluded.issue_count",
            params![
                report.root_id,
                report.started_at_ms,
                report.completed_at_ms,
                sqlite_usize(report.discovered_count, "discovered count")?,
                sqlite_usize(report.issues.len(), "issue count")?,
            ],
        )?;
        transaction.commit()?;

        Ok(ScanApplySummary {
            root_id: report.root_id,
            discovered_count: report.discovered_count,
            issue_count: report.issues.len(),
            removed_location_count,
        })
    }

    /// Claims the durable single-writer scan lease for a root.
    ///
    /// An expired lease is replaced atomically and its scan identifier is returned for recovery
    /// evidence. A live lease owned by another scan is never stolen.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid lease window, a concurrent live scan, or a failed transaction.
    pub fn begin_scan(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        lease_duration_ms: i64,
    ) -> Result<ScanClaim, CatalogError> {
        if lease_duration_ms <= 0 {
            return Err(CatalogError::InvalidScanLease);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let claimed_at_ms =
            transaction.query_row("SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)", [], |row| {
                row.get::<_, i64>(0)
            })?;
        let lease_expires_at_ms = claimed_at_ms
            .checked_add(lease_duration_ms)
            .ok_or(CatalogError::InvalidScanLease)?;
        let claim = begin_scan_in_transaction(&transaction, progress, claimed_at_ms, lease_expires_at_ms)?;
        transaction.commit()?;
        Ok(claim)
    }

    #[cfg(test)]
    fn begin_scan_at(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        claimed_at_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<ScanClaim, CatalogError> {
        if lease_expires_at_ms <= claimed_at_ms {
            return Err(CatalogError::InvalidScanLease);
        }
        let transaction = self.connection.transaction()?;
        let claim = begin_scan_in_transaction(&transaction, progress, claimed_at_ms, lease_expires_at_ms)?;
        transaction.commit()?;
        Ok(claim)
    }

    /// Commits one bounded scanner batch without reconciling locations not yet visited.
    ///
    /// # Errors
    ///
    /// Returns an error when a byte count exceeds `SQLite`'s range or the batch transaction fails.
    pub fn apply_scan_batch(
        &mut self,
        batch: &ScanBatch,
        lease_duration_ms: i64,
    ) -> Result<usize, CatalogError> {
        if lease_duration_ms <= 0 {
            return Err(CatalogError::InvalidScanLease);
        }
        let fts5_enabled = self.fts5_enabled;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        renew_scan_lease_live_in_transaction(&transaction, &batch.progress, lease_duration_ms)?;
        apply_scan_batch_in_transaction(&transaction, batch, fts5_enabled)?;
        extend_scan_lease_before_commit_in_transaction(
            &transaction,
            batch.progress.root_id,
            batch.progress.scan_id,
            lease_duration_ms,
        )?;
        transaction.commit()?;
        Ok(batch.assets.len())
    }

    #[cfg(test)]
    fn apply_scan_batch_at(
        &mut self,
        batch: &ScanBatch,
        renewed_at_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<usize, CatalogError> {
        if lease_expires_at_ms <= renewed_at_ms {
            return Err(CatalogError::InvalidScanLease);
        }
        let fts5_enabled = self.fts5_enabled;
        let transaction = self.connection.transaction()?;
        renew_scan_lease_in_transaction(&transaction, &batch.progress, renewed_at_ms, lease_expires_at_ms)?;
        apply_scan_batch_in_transaction(&transaction, batch, fts5_enabled)?;
        transaction.commit()?;
        Ok(batch.assets.len())
    }

    /// Finalizes a fully consumed batched scan and reconciles locations no longer present.
    ///
    /// # Errors
    ///
    /// Returns an error when a count exceeds `SQLite`'s range or the final transaction fails.
    pub fn complete_scan(&mut self, completion: &ScanCompletion) -> Result<ScanApplySummary, CatalogError> {
        let progress = &completion.progress;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ensure_scan_lease_live_in_transaction(&transaction, progress.root_id, progress.scan_id)?;
        let summary = complete_scan_in_transaction(&transaction, completion)?;
        transaction.commit()?;
        Ok(summary)
    }

    #[cfg(test)]
    fn complete_scan_at(
        &mut self,
        completion: &ScanCompletion,
        lease_checked_at_ms: i64,
    ) -> Result<ScanApplySummary, CatalogError> {
        let progress = &completion.progress;
        let transaction = self.connection.transaction()?;
        ensure_scan_lease_in_transaction(
            &transaction,
            progress.root_id,
            progress.scan_id,
            lease_checked_at_ms,
        )?;
        let summary = complete_scan_in_transaction(&transaction, completion)?;
        transaction.commit()?;
        Ok(summary)
    }

    /// Releases a matching scan lease without reconciling unseen locations.
    ///
    /// # Errors
    ///
    /// Returns an error when the lease deletion cannot be committed.
    pub fn cancel_scan(&self, root_id: Uuid, scan_id: Uuid) -> Result<bool, CatalogError> {
        let deleted = self.connection.execute(
            "DELETE FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![root_id, scan_id],
        )?;
        Ok(deleted > 0)
    }

    /// Renews a matching live scan lease without mutating scan progress counters.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid renewal window, an expired/fenced owner, or a failed `SQLite`
    /// update.
    pub fn heartbeat_scan(
        &mut self,
        root_id: Uuid,
        scan_id: Uuid,
        lease_duration_ms: i64,
    ) -> Result<(), CatalogError> {
        if lease_duration_ms <= 0 {
            return Err(CatalogError::InvalidScanLease);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        heartbeat_scan_live_in_transaction(&transaction, root_id, scan_id, lease_duration_ms)?;
        transaction.commit()?;
        Ok(())
    }

    #[cfg(test)]
    fn heartbeat_scan_at(
        &self,
        root_id: Uuid,
        scan_id: Uuid,
        renewed_at_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<(), CatalogError> {
        if lease_expires_at_ms <= renewed_at_ms {
            return Err(CatalogError::InvalidScanLease);
        }
        let updated = self.connection.execute(
            "UPDATE active_root_scans
             SET lease_expires_at = MAX(lease_expires_at, ?4)
             WHERE root_id = ?1
               AND scan_id = ?2
               AND lease_expires_at > ?3",
            params![root_id, scan_id, renewed_at_ms, lease_expires_at_ms],
        )?;
        if updated == 0 {
            return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
        }
        Ok(())
    }

    /// Loads one stable page of browse assets for a root.
    ///
    /// # Errors
    ///
    /// Returns an error when paging values cannot be represented, `SQLite` access fails, or a stored
    /// browse row is malformed.
    pub fn list_browse_assets(
        &self,
        root_id: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM asset_locations WHERE root_id = ?1",
            [root_id],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "browse total",
        })?;
        let query_limit = sqlite_usize(limit.max(1), "browse limit")?;
        let query_offset = sqlite_usize(offset, "browse offset")?;
        let mut statement = self.connection.prepare_cached(
            "SELECT
               assets.id,
               locations.root_id,
               roots.path,
               locations.relative_path,
               assets.media_type,
               assets.width,
               assets.height,
               assets.rating,
               assets.favorite,
               assets.label,
               assets.missing,
               assets.geometry_revision,
               COALESCE(geometry.quarter_turns, 0),
               COALESCE(geometry.straighten_degrees, 0),
               geometry.crop_x,
               geometry.crop_y,
               geometry.crop_width,
               geometry.crop_height,
               (
                 SELECT cache.relative_path
                 FROM cache_entries cache
                 WHERE cache.asset_id = assets.id
                   AND cache.representation = 'preview'
                   AND cache.geometry_revision = assets.geometry_revision
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             WHERE locations.root_id = ?1
             ORDER BY locations.relative_path COLLATE NOCASE, assets.id
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = statement.query_map(params![root_id, query_limit, query_offset], |row| {
            stored_browse_asset_from_row(row, 0)
        })?;
        let mut assets = Vec::new();
        for row in rows {
            assets.push(row?.try_into_browse_asset()?);
        }
        Ok(BrowsePage {
            root_id,
            offset,
            total,
            assets,
        })
    }

    /// Inserts or refreshes a cache-entry record.
    ///
    /// # Errors
    ///
    /// Returns an error when an unsigned value exceeds `SQLite`'s range or the write fails.
    pub fn upsert_cache_entry(&self, entry: &CacheEntryRecord) -> Result<(), CatalogError> {
        self.connection.execute(
            "INSERT INTO cache_entries (
               cache_key, asset_id, representation, lod, geometry_revision, color_space,
               relative_path, byte_size, last_accessed_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(cache_key) DO UPDATE SET
               relative_path = excluded.relative_path,
               byte_size = excluded.byte_size,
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
                entry.last_accessed_at,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    /// Finds the most recently accessed path for an exact cache representation.
    ///
    /// # Errors
    ///
    /// Returns an error when the geometry revision exceeds `SQLite`'s range or the query fails.
    pub fn cache_entry_path(
        &self,
        asset_id: Uuid,
        representation: &str,
        lod: u32,
        geometry_revision: u64,
    ) -> Result<Option<PathBuf>, CatalogError> {
        let geometry_revision = sqlite_integer(geometry_revision, "cache geometry revision")?;
        self.connection
            .query_row(
                "SELECT relative_path
                 FROM cache_entries
                 WHERE asset_id = ?1
                   AND representation = ?2
                   AND lod = ?3
                   AND geometry_revision = ?4
                 ORDER BY last_accessed_at DESC
                 LIMIT 1",
                params![asset_id, representation, i64::from(lod), geometry_revision],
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
                    relative_path, byte_size, last_accessed_at, created_at
             FROM cache_entries
             WHERE representation = ?1
             ORDER BY last_accessed_at ASC, created_at ASC, cache_key ASC",
        )?;
        let rows = statement.query_map([representation], |row| {
            let geometry_revision = row.get::<_, i64>(4)?;
            let byte_size = row.get::<_, i64>(7)?;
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
        representation: &str,
        relative_path: &Path,
    ) -> Result<bool, CatalogError> {
        let found = self
            .connection
            .query_row(
                "SELECT 1
                 FROM cache_entries cache
                 JOIN assets ON assets.id = cache.asset_id
                 WHERE cache.asset_id = ?1
                   AND cache.representation = ?2
                   AND cache.relative_path = ?3
                   AND cache.geometry_revision = assets.geometry_revision
                 LIMIT 1",
                params![asset_id, representation, path_to_database_text(relative_path)],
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

    /// Rotates one asset and persists its new geometry revision.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset or stored geometry is invalid, or persistence fails.
    pub fn rotate_asset(
        &mut self,
        asset_id: Uuid,
        clockwise: bool,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let current = self.geometry_edit(asset_id)?.unwrap_or_default();
        let rotated = if clockwise {
            current.rotate_clockwise()
        } else {
            current.rotate_counterclockwise()
        };
        self.save_geometry_edit(asset_id, &rotated, updated_at)?;
        Ok(rotated)
    }

    /// Rotates a batch of assets in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for duplicate or missing assets, malformed geometry, or a failed `SQLite`
    /// transaction.
    pub fn rotate_assets(
        &mut self,
        asset_ids: &[Uuid],
        clockwise: bool,
        updated_at: i64,
    ) -> Result<Vec<(Uuid, GeometryEdit)>, CatalogError> {
        let mut unique_ids = HashSet::with_capacity(asset_ids.len());
        let mut edits = Vec::with_capacity(asset_ids.len());
        for asset_id in asset_ids {
            if !unique_ids.insert(*asset_id) {
                return Err(CatalogError::DuplicateAssetMutation(*asset_id));
            }
            if !self.asset_exists(*asset_id)? {
                return Err(CatalogError::AssetNotFound(*asset_id));
            }
            let current = self.geometry_edit(*asset_id)?.unwrap_or_default();
            let rotated = if clockwise {
                current.rotate_clockwise()
            } else {
                current.rotate_counterclockwise()
            };
            edits.push((*asset_id, rotated));
        }

        let transaction = self.connection.transaction()?;
        for (asset_id, edit) in &edits {
            save_geometry_edit_in_transaction(&transaction, *asset_id, edit, updated_at)?;
        }
        transaction.commit()?;
        Ok(edits)
    }

    /// Sets or clears a centered crop aspect ratio for an asset.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset is missing usable dimensions, the aspect ratio is invalid,
    /// geometry cannot be represented, or persistence fails.
    pub fn set_asset_crop_aspect(
        &mut self,
        asset_id: Uuid,
        aspect_ratio: Option<f64>,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let mut edit = self.geometry_edit(asset_id)?.unwrap_or_default();
        match aspect_ratio {
            Some(aspect_ratio) => {
                let (width, height) = self.asset_dimensions(asset_id)?;
                let source_size = PixelSize::new(width, height)
                    .map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
                edit.set_centered_crop_for_aspect(source_size, aspect_ratio)?;
            }
            None => edit.set_crop(None)?,
        }
        self.save_geometry_edit(asset_id, &edit, updated_at)?;
        Ok(edit)
    }

    /// Sets crop and straighten geometry for an asset.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset is missing usable dimensions, geometry is invalid, or
    /// persistence fails.
    pub fn set_asset_geometry(
        &mut self,
        asset_id: Uuid,
        crop: Option<NormalizedRect>,
        straighten_degrees: f64,
        updated_at: i64,
    ) -> Result<GeometryEdit, CatalogError> {
        let (width, height) = self.asset_dimensions(asset_id)?;
        let source_size =
            PixelSize::new(width, height).map_err(|_| CatalogError::MissingAssetDimensions(asset_id))?;
        let mut edit = self.geometry_edit(asset_id)?.unwrap_or_default();
        edit.set_crop_and_straighten(source_size, crop, straighten_degrees)?;
        self.save_geometry_edit(asset_id, &edit, updated_at)?;
        Ok(edit)
    }

    /// Persists a complete geometry edit and its asset revision atomically.
    ///
    /// # Errors
    ///
    /// Returns an error when the asset or edit is invalid, a revision exceeds `SQLite`'s range, or
    /// the transaction fails.
    pub fn save_geometry_edit(
        &mut self,
        asset_id: Uuid,
        edit: &GeometryEdit,
        updated_at: i64,
    ) -> Result<(), CatalogError> {
        let transaction = self.connection.transaction()?;
        save_geometry_edit_in_transaction(&transaction, asset_id, edit, updated_at)?;
        transaction.commit()?;
        Ok(())
    }

    /// Loads an asset's optional geometry edit.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or the stored geometry row is malformed.
    pub fn geometry_edit(&self, asset_id: Uuid) -> Result<Option<GeometryEdit>, CatalogError> {
        let stored = self
            .connection
            .query_row(
                "SELECT quarter_turns, flip_horizontal, flip_vertical,
                        straighten_degrees, crop_x, crop_y, crop_width, crop_height, revision
                 FROM geometry_edits
                 WHERE asset_id = ?1",
                [asset_id],
                |row| {
                    Ok(StoredGeometry {
                        quarter_turns: row.get(0)?,
                        flip_horizontal: row.get(1)?,
                        flip_vertical: row.get(2)?,
                        straighten_degrees: row.get(3)?,
                        crop_x: row.get(4)?,
                        crop_y: row.get(5)?,
                        crop_width: row.get(6)?,
                        crop_height: row.get(7)?,
                        revision: row.get(8)?,
                    })
                },
            )
            .optional()?;

        stored.map(|row| row.into_geometry_edit(asset_id)).transpose()
    }

    /// Replaces one asset's full-text search document.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Fts5Disabled`] when search is unavailable, or another catalogue
    /// error when the transaction fails.
    pub fn replace_search_document(&mut self, document: &SearchDocument) -> Result<(), CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }

        let transaction = self.connection.transaction()?;
        let asset_id = document.asset_id.to_string();
        transaction.execute("DELETE FROM asset_search WHERE asset_id = ?1", [&asset_id])?;
        transaction.execute(
            "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                asset_id,
                document.file_name,
                document.path,
                document.tags,
                document.metadata
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Searches the `FTS5` index and returns matching asset identifiers.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, the limit is out of range, `SQLite` access fails, or
    /// an indexed asset identifier is malformed.
    pub fn search_asset_ids(&self, query: &str, limit: usize) -> Result<Vec<Uuid>, CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }

        let limit = u64::try_from(limit).map_err(|_| CatalogError::IntegerOverflow {
            field: "search limit",
        })?;
        let limit = sqlite_integer(limit, "search limit")?;
        let mut statement = self.connection.prepare_cached(
            "SELECT asset_id
             FROM asset_search
             WHERE asset_search MATCH ?1
             ORDER BY bm25(asset_search)
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![query, limit], |row| row.get::<_, String>(0))?;
        let mut asset_ids = Vec::new();

        for row in rows {
            let raw_id = row?;
            let asset_id =
                Uuid::parse_str(&raw_id).map_err(|_| CatalogError::InvalidAssetIdentifier(raw_id.clone()))?;
            asset_ids.push(asset_id);
        }

        Ok(asset_ids)
    }

    /// Searches one root and returns stable, paged browse records with their canonical layout index.
    ///
    /// User text is converted to a quoted prefix query so punctuation cannot accidentally become
    /// `FTS5` syntax. Results are ranked by relevance while `layout_index` retains the root's normal
    /// path ordering used by grid and Focus navigation.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, paging values cannot be represented, `SQLite`
    /// access fails, or a stored browse row is malformed.
    pub fn search_browse_assets(
        &self,
        root_id: Uuid,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<SearchBrowsePage, CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }

        let normalized_query = query.trim().to_owned();
        let Some(fts_query) = fts_prefix_query(&normalized_query) else {
            return Ok(SearchBrowsePage {
                root_id,
                query: normalized_query,
                offset,
                total: 0,
                assets: Vec::new(),
            });
        };
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             WHERE asset_search MATCH ?2",
            params![root_id, fts_query],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "search total",
        })?;
        let query_limit = sqlite_usize(limit.max(1), "search limit")?;
        let query_offset = sqlite_usize(offset, "search offset")?;
        let mut statement = self.connection.prepare_cached(
            "SELECT
               assets.id,
               locations.root_id,
               roots.path,
               locations.relative_path,
               assets.media_type,
               assets.width,
               assets.height,
               assets.rating,
               assets.favorite,
               assets.label,
               assets.missing,
               assets.geometry_revision,
               COALESCE(geometry.quarter_turns, 0),
               COALESCE(geometry.straighten_degrees, 0),
               geometry.crop_x,
               geometry.crop_y,
               geometry.crop_width,
               geometry.crop_height,
               (
                 SELECT cache.relative_path
                 FROM cache_entries cache
                 WHERE cache.asset_id = assets.id
                   AND cache.representation = 'preview'
                   AND cache.geometry_revision = assets.geometry_revision
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             WHERE asset_search MATCH ?2
             ORDER BY bm25(asset_search), locations.relative_path COLLATE NOCASE, assets.id
             LIMIT ?3 OFFSET ?4",
        )?;
        let rows = statement.query_map(params![root_id, fts_query, query_limit, query_offset], |row| {
            stored_browse_asset_from_row(row, 0)
        })?;
        let mut stored_assets = Vec::new();
        for row in rows {
            stored_assets.push(row?);
        }

        let desired_ids = stored_assets
            .iter()
            .map(|asset| (asset.asset_id, asset.relative_path.clone()))
            .collect::<HashSet<_>>();
        let mut layout_indices = HashMap::with_capacity(desired_ids.len());
        if !desired_ids.is_empty() {
            let mut layout_statement = self.connection.prepare_cached(
                "SELECT asset_id, relative_path
                 FROM asset_locations INDEXED BY asset_locations_root_layout_idx
                 WHERE root_id = ?1
                 ORDER BY relative_path COLLATE NOCASE, asset_id",
            )?;
            let layout_rows = layout_statement.query_map([root_id], |row| {
                Ok((row.get::<_, Uuid>(0)?, row.get::<_, String>(1)?))
            })?;
            for (layout_index, row) in layout_rows.enumerate() {
                let location_key = row?;
                if desired_ids.contains(&location_key) {
                    layout_indices.insert(location_key, layout_index);
                }
            }
        }
        let mut assets = Vec::with_capacity(stored_assets.len());
        for stored_asset in stored_assets {
            let layout_index = layout_indices
                .get(&(stored_asset.asset_id, stored_asset.relative_path.clone()))
                .copied()
                .ok_or(CatalogError::AssetNotFound(stored_asset.asset_id))?;
            assets.push(SearchBrowseAssetRecord {
                layout_index,
                asset: stored_asset.try_into_browse_asset()?,
            });
        }

        Ok(SearchBrowsePage {
            root_id,
            query: normalized_query,
            offset,
            total,
            assets,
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

    fn asset_dimensions(&self, asset_id: Uuid) -> Result<(u32, u32), CatalogError> {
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

#[derive(Debug)]
struct StoredBrowseAsset {
    asset_id: Uuid,
    root_id: Uuid,
    root_path: String,
    relative_path: String,
    media_type: String,
    width: Option<i64>,
    height: Option<i64>,
    rating: i64,
    favorite: i64,
    label: Option<String>,
    missing: i64,
    geometry_revision: i64,
    quarter_turns: i64,
    straighten_degrees: f64,
    crop_x: Option<f64>,
    crop_y: Option<f64>,
    crop_width: Option<f64>,
    crop_height: Option<f64>,
    preview_cache_path: Option<String>,
}

fn stored_browse_asset_from_row(
    row: &rusqlite::Row<'_>,
    start: usize,
) -> rusqlite::Result<StoredBrowseAsset> {
    Ok(StoredBrowseAsset {
        asset_id: row.get(start)?,
        root_id: row.get(start + 1)?,
        root_path: row.get(start + 2)?,
        relative_path: row.get(start + 3)?,
        media_type: row.get(start + 4)?,
        width: row.get(start + 5)?,
        height: row.get(start + 6)?,
        rating: row.get(start + 7)?,
        favorite: row.get(start + 8)?,
        label: row.get(start + 9)?,
        missing: row.get(start + 10)?,
        geometry_revision: row.get(start + 11)?,
        quarter_turns: row.get(start + 12)?,
        straighten_degrees: row.get(start + 13)?,
        crop_x: row.get(start + 14)?,
        crop_y: row.get(start + 15)?,
        crop_width: row.get(start + 16)?,
        crop_height: row.get(start + 17)?,
        preview_cache_path: row.get(start + 18)?,
    })
}

impl StoredBrowseAsset {
    fn try_into_browse_asset(self) -> Result<BrowseAssetRecord, CatalogError> {
        let width = self
            .width
            .map(|value| {
                u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field: "asset width" })
            })
            .transpose()?;
        let height = self
            .height
            .map(|value| {
                u32::try_from(value).map_err(|_| CatalogError::IntegerOverflow {
                    field: "asset height",
                })
            })
            .transpose()?;
        let rating = u8::try_from(self.rating).map_err(|_| CatalogError::InvalidRating(u8::MAX))?;
        if rating > 5 {
            return Err(CatalogError::InvalidRating(rating));
        }
        let geometry_revision =
            u64::try_from(self.geometry_revision).map_err(|_| CatalogError::IntegerOverflow {
                field: "stored geometry revision",
            })?;
        let quarter_turns =
            u8::try_from(self.quarter_turns).map_err(|_| CatalogError::MalformedGeometry(self.asset_id))?;
        if quarter_turns > 3 {
            return Err(CatalogError::MalformedGeometry(self.asset_id));
        }
        let crop = match (self.crop_x, self.crop_y, self.crop_width, self.crop_height) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(
                NormalizedRect::new(x, y, width, height)
                    .map_err(|_| CatalogError::MalformedGeometry(self.asset_id))?,
            ),
            _ => return Err(CatalogError::MalformedGeometry(self.asset_id)),
        };
        let file_name = Path::new(&self.relative_path)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let absolute_path = Path::new(&self.root_path)
            .join(Path::new(&self.relative_path))
            .to_string_lossy()
            .into_owned();
        Ok(BrowseAssetRecord {
            asset_id: self.asset_id,
            root_id: self.root_id,
            absolute_path,
            relative_path: self.relative_path,
            file_name,
            media_type: self.media_type,
            width,
            height,
            rating,
            favorite: database_boolean(self.favorite, self.asset_id)?,
            label: self.label,
            missing: database_boolean(self.missing, self.asset_id)?,
            geometry_revision,
            quarter_turns,
            straighten_degrees: self.straighten_degrees,
            crop,
            preview_cache_path: self.preview_cache_path,
        })
    }
}

fn upsert_scan_root_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    root_path_key: &NativePathKey,
    root_path_display: &str,
    root_path: &str,
    started_at_ms: i64,
) -> Result<(), CatalogError> {
    transaction.execute(
        "INSERT INTO roots (id, path, path_key, path_display, path_key_verified, volume_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)
         ON CONFLICT(id) DO UPDATE SET
           path = excluded.path,
           path_key = excluded.path_key,
           path_display = excluded.path_display,
           path_key_verified = excluded.path_key_verified",
        params![
            root_id,
            root_path,
            root_path_key.as_blob(),
            root_path_display,
            1_i64,
            started_at_ms,
        ],
    )?;
    Ok(())
}

fn begin_scan_in_transaction(
    transaction: &Transaction<'_>,
    progress: &atlas_library_scanner::ScanProgress,
    claimed_at_ms: i64,
    lease_expires_at_ms: i64,
) -> Result<ScanClaim, CatalogError> {
    upsert_scan_root_in_transaction(
        transaction,
        progress.root_id,
        &progress.root_path_key,
        &progress.root_path_display,
        &progress.root_path,
        progress.started_at_ms,
    )?;
    let active = transaction
        .query_row(
            "SELECT scan_id, lease_expires_at
             FROM active_root_scans
             WHERE root_id = ?1",
            [progress.root_id],
            |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    if let Some((scan_id, active_expiry)) = active
        && scan_id != progress.scan_id
        && active_expiry > claimed_at_ms
    {
        return Err(CatalogError::ScanAlreadyRunning {
            root_id: progress.root_id,
            scan_id,
            lease_expires_at_ms: active_expiry,
        });
    }
    let recovered_scan_id = active
        .map(|(scan_id, _)| scan_id)
        .filter(|scan_id| *scan_id != progress.scan_id);
    if let Some(recovered_scan_id) = recovered_scan_id {
        // Staging is owned by the `(root_id, scan_id)` parent. Deleting an expired owner before
        // creating the new fenced lease makes SQLite cascade every stale observation; rewriting
        // `scan_id` in place would violate that composite foreign-key contract.
        transaction.execute(
            "DELETE FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
            params![progress.root_id, recovered_scan_id],
        )?;
    }
    transaction.execute(
        "INSERT INTO active_root_scans (
           root_id, scan_id, started_at, lease_expires_at,
           processed_count, total_count, discovered_count, issue_count
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(root_id) DO UPDATE SET
           scan_id = excluded.scan_id,
           started_at = excluded.started_at,
           lease_expires_at = excluded.lease_expires_at,
           processed_count = excluded.processed_count,
           total_count = excluded.total_count,
           discovered_count = excluded.discovered_count,
           issue_count = excluded.issue_count",
        params![
            progress.root_id,
            progress.scan_id,
            progress.started_at_ms,
            lease_expires_at_ms,
            sqlite_usize(progress.processed_count, "scan processed count")?,
            sqlite_usize(progress.total_count, "scan total count")?,
            sqlite_usize(progress.discovered_count, "scan discovered count")?,
            sqlite_usize(progress.issue_count, "scan issue count")?,
        ],
    )?;
    Ok(ScanClaim { recovered_scan_id })
}

fn apply_scan_batch_in_transaction(
    transaction: &Transaction<'_>,
    batch: &ScanBatch,
    fts5_enabled: bool,
) -> Result<(), CatalogError> {
    upsert_scan_root_in_transaction(
        transaction,
        batch.progress.root_id,
        &batch.progress.root_path_key,
        &batch.progress.root_path_display,
        &batch.progress.root_path,
        batch.progress.started_at_ms,
    )?;
    for scanned in &batch.assets {
        upsert_scanned_asset_in_transaction(
            transaction,
            scanned,
            batch.progress.scan_id,
            batch.progress.started_at_ms,
            batch.progress.started_at_ms,
        )?;
    }
    if fts5_enabled {
        replace_scanned_search_documents_in_transaction(transaction, &batch.assets)?;
    }
    touch_observed_paths_in_transaction(
        transaction,
        batch.progress.root_id,
        batch.progress.scan_id,
        &batch.observed_paths,
    )?;
    Ok(())
}

fn complete_scan_in_transaction(
    transaction: &Transaction<'_>,
    completion: &ScanCompletion,
) -> Result<ScanApplySummary, CatalogError> {
    let progress = &completion.progress;
    upsert_scan_root_in_transaction(
        transaction,
        progress.root_id,
        &progress.root_path_key,
        &progress.root_path_display,
        &progress.root_path,
        progress.started_at_ms,
    )?;
    let removed_location_count = if completion.reconciliation_safe {
        reconcile_stale_locations_in_transaction(
            transaction,
            progress.root_id,
            progress.scan_id,
            completion.completed_at_ms,
        )?
    } else {
        0
    };
    transaction.execute(
        "INSERT INTO root_scan_state (
           root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
         ) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(root_id) DO UPDATE SET
           last_scan_started_at = excluded.last_scan_started_at,
           last_scan_completed_at = excluded.last_scan_completed_at,
           discovered_count = excluded.discovered_count,
           issue_count = excluded.issue_count",
        params![
            progress.root_id,
            progress.started_at_ms,
            completion.completed_at_ms,
            sqlite_usize(progress.discovered_count, "discovered count")?,
            sqlite_usize(progress.issue_count, "issue count")?,
        ],
    )?;
    transaction.execute(
        "DELETE FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
        params![progress.root_id, progress.scan_id],
    )?;
    Ok(ScanApplySummary {
        root_id: progress.root_id,
        discovered_count: progress.discovered_count,
        issue_count: progress.issue_count,
        removed_location_count,
    })
}

#[cfg(test)]
fn ensure_scan_lease_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    observed_at_ms: i64,
) -> Result<(), CatalogError> {
    let owns_lease = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM active_root_scans
           WHERE root_id = ?1 AND scan_id = ?2 AND lease_expires_at > ?3
         )",
        params![root_id, scan_id, observed_at_ms],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if !owns_lease {
        return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
    }
    Ok(())
}

fn ensure_scan_lease_live_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
) -> Result<(), CatalogError> {
    let owns_lease = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM active_root_scans
           WHERE root_id = ?1
             AND scan_id = ?2
             AND lease_expires_at > CAST(unixepoch('subsec') * 1000 AS INTEGER)
         )",
        params![root_id, scan_id],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if !owns_lease {
        return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
    }
    Ok(())
}

fn heartbeat_scan_live_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    lease_duration_ms: i64,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
        "WITH clock(now_ms) AS (
           SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)
         )
         UPDATE active_root_scans
         SET lease_expires_at = MAX(
           lease_expires_at,
           (SELECT now_ms FROM clock) + ?3
         )
         WHERE root_id = ?1
           AND scan_id = ?2
           AND lease_expires_at > (SELECT now_ms FROM clock)",
        params![root_id, scan_id, lease_duration_ms],
    )?;
    if updated == 0 {
        return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
    }
    Ok(())
}

fn renew_scan_lease_live_in_transaction(
    transaction: &Transaction<'_>,
    progress: &atlas_library_scanner::ScanProgress,
    lease_duration_ms: i64,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
        "WITH clock(now_ms) AS (
           SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)
         )
         UPDATE active_root_scans
         SET lease_expires_at = MAX(
               lease_expires_at,
               (SELECT now_ms FROM clock) + ?3
             ),
             processed_count = ?4,
             total_count = ?5,
             discovered_count = ?6,
             issue_count = ?7
         WHERE root_id = ?1
           AND scan_id = ?2
           AND lease_expires_at > (SELECT now_ms FROM clock)",
        params![
            progress.root_id,
            progress.scan_id,
            lease_duration_ms,
            sqlite_usize(progress.processed_count, "scan processed count")?,
            sqlite_usize(progress.total_count, "scan total count")?,
            sqlite_usize(progress.discovered_count, "scan discovered count")?,
            sqlite_usize(progress.issue_count, "scan issue count")?,
        ],
    )?;
    if updated == 0 {
        return Err(CatalogError::ScanLeaseLost {
            root_id: progress.root_id,
            scan_id: progress.scan_id,
        });
    }
    Ok(())
}

fn extend_scan_lease_before_commit_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    lease_duration_ms: i64,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
        "UPDATE active_root_scans
         SET lease_expires_at = MAX(
           lease_expires_at,
           CAST(unixepoch('subsec') * 1000 AS INTEGER) + ?3
         )
         WHERE root_id = ?1 AND scan_id = ?2",
        params![root_id, scan_id, lease_duration_ms],
    )?;
    if updated == 0 {
        return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
    }
    Ok(())
}

#[cfg(test)]
fn renew_scan_lease_in_transaction(
    transaction: &Transaction<'_>,
    progress: &atlas_library_scanner::ScanProgress,
    renewed_at_ms: i64,
    lease_expires_at_ms: i64,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
        "UPDATE active_root_scans
         SET lease_expires_at = MAX(lease_expires_at, ?3),
             processed_count = ?4,
             total_count = ?5,
             discovered_count = ?6,
             issue_count = ?7
         WHERE root_id = ?1 AND scan_id = ?2 AND lease_expires_at > ?8",
        params![
            progress.root_id,
            progress.scan_id,
            lease_expires_at_ms,
            sqlite_usize(progress.processed_count, "scan processed count")?,
            sqlite_usize(progress.total_count, "scan total count")?,
            sqlite_usize(progress.discovered_count, "scan discovered count")?,
            sqlite_usize(progress.issue_count, "scan issue count")?,
            renewed_at_ms,
        ],
    )?;
    if updated == 0 {
        return Err(CatalogError::ScanLeaseLost {
            root_id: progress.root_id,
            scan_id: progress.scan_id,
        });
    }
    Ok(())
}

fn reconcile_stale_locations_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    completed_at_ms: i64,
) -> Result<usize, CatalogError> {
    let affected_asset_ids = {
        let mut statement = transaction.prepare(
            "SELECT DISTINCT asset_id
             FROM asset_locations
             WHERE root_id = ?1
               AND (last_seen_scan_id IS NULL OR last_seen_scan_id != ?2)",
        )?;
        statement
            .query_map(params![root_id, scan_id], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let removed_location_count = transaction.execute(
        "DELETE FROM asset_locations
         WHERE root_id = ?1
           AND (last_seen_scan_id IS NULL OR last_seen_scan_id != ?2)",
        params![root_id, scan_id],
    )?;
    for asset_id in affected_asset_ids {
        transaction.execute(
            "UPDATE assets
             SET missing = CASE
               WHEN EXISTS (SELECT 1 FROM asset_locations locations WHERE locations.asset_id = assets.id)
               THEN 0 ELSE 1 END,
               updated_at = ?1
             WHERE id = ?2",
            params![completed_at_ms, asset_id],
        )?;
    }
    Ok(removed_location_count)
}

fn touch_observed_paths_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    observed_paths: &[String],
) -> Result<(), CatalogError> {
    let mut statement = transaction.prepare_cached(
        "UPDATE asset_locations
         SET last_seen_scan_id = ?3
         WHERE root_id = ?1 AND relative_path = ?2 AND last_seen_scan_id IS NOT ?3",
    )?;
    for relative_path in observed_paths {
        statement.execute(params![root_id, relative_path, scan_id])?;
    }
    Ok(())
}

fn upsert_scanned_asset_in_transaction(
    transaction: &Transaction<'_>,
    scanned: &ScannedAsset,
    scan_id: Uuid,
    started_at_ms: i64,
    updated_at_ms: i64,
) -> Result<(), CatalogError> {
    transaction.execute(
        "INSERT INTO assets (
           id, content_hash, media_type, width, height, captured_at,
           rating, favorite, label, missing, geometry_revision, created_at, updated_at
         ) VALUES (?1, NULL, ?2, ?3, ?4, NULL, 0, 0, NULL, 0, 0, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
           media_type = excluded.media_type,
           width = excluded.width,
           height = excluded.height,
           missing = 0,
           updated_at = excluded.updated_at
         WHERE assets.media_type IS NOT excluded.media_type
            OR assets.width IS NOT excluded.width
            OR assets.height IS NOT excluded.height
            OR assets.missing != 0",
        params![
            scanned.asset_id,
            scanned.media_type,
            i64::from(scanned.width),
            i64::from(scanned.height),
            started_at_ms,
            updated_at_ms,
        ],
    )?;
    transaction.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
           asset_id_search, last_seen_scan_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT(root_id, relative_path_key) WHERE relative_path_key IS NOT NULL DO UPDATE SET
           asset_id = excluded.asset_id,
           relative_path_key = excluded.relative_path_key,
           relative_path_display = excluded.relative_path_display,
           file_id = excluded.file_id,
           file_id_key = excluded.file_id_key,
           path_key_verified = excluded.path_key_verified,
           byte_size = excluded.byte_size,
           modified_at = excluded.modified_at,
           last_seen_at = excluded.last_seen_at,
           asset_id_search = excluded.asset_id_search,
           last_seen_scan_id = excluded.last_seen_scan_id",
        params![
            Uuid::new_v4(),
            scanned.asset_id,
            scanned.root_id,
            scanned.relative_path,
            scanned.relative_path_key.as_blob(),
            scanned.relative_path_display,
            scanned.file_id,
            scanned.file_id_key.as_ref().map(NativeFileIdKey::as_blob),
            1_i64,
            sqlite_integer(scanned.byte_size, "scanned byte size")?,
            scanned.modified_at_ms,
            started_at_ms,
            scanned.asset_id.to_string(),
            scan_id,
        ],
    )?;
    Ok(())
}

fn replace_scanned_search_documents_in_transaction(
    transaction: &Transaction<'_>,
    assets: &[ScannedAsset],
) -> Result<(), CatalogError> {
    if assets.is_empty() {
        return Ok(());
    }
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_asset_search_documents (
           asset_id TEXT PRIMARY KEY NOT NULL,
           file_name TEXT NOT NULL,
           path TEXT NOT NULL,
           tags TEXT NOT NULL,
           metadata TEXT NOT NULL
         ) WITHOUT ROWID;
         DELETE FROM pending_asset_search_documents;",
    )?;
    {
        let mut stage = transaction.prepare_cached(
            "INSERT INTO pending_asset_search_documents (asset_id, file_name, path, tags, metadata)
             VALUES (?1, ?2, ?3, '', ?4)
             ON CONFLICT(asset_id) DO UPDATE SET
               file_name = excluded.file_name,
               path = excluded.path,
               tags = excluded.tags,
               metadata = excluded.metadata",
        )?;
        for scanned in assets {
            stage.execute(params![
                scanned.asset_id.to_string(),
                scanned.file_name,
                scanned.relative_path,
                format!("{} {}x{}", scanned.media_type, scanned.width, scanned.height),
            ])?;
        }
    }
    transaction.execute(
        "DELETE FROM asset_search
         WHERE asset_id IN (SELECT asset_id FROM pending_asset_search_documents)",
        [],
    )?;
    transaction.execute(
        "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
         SELECT asset_id, file_name, path, tags, metadata
         FROM pending_asset_search_documents",
        [],
    )?;
    transaction.execute("DELETE FROM pending_asset_search_documents", [])?;
    Ok(())
}

fn fts_prefix_query(query: &str) -> Option<String> {
    let terms = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

#[derive(Debug)]
struct StoredGeometry {
    quarter_turns: i64,
    flip_horizontal: i64,
    flip_vertical: i64,
    straighten_degrees: f64,
    crop_x: Option<f64>,
    crop_y: Option<f64>,
    crop_width: Option<f64>,
    crop_height: Option<f64>,
    revision: i64,
}

impl StoredGeometry {
    fn into_geometry_edit(self, asset_id: Uuid) -> Result<GeometryEdit, CatalogError> {
        let quarter_turns =
            u8::try_from(self.quarter_turns).map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        let revision = u64::try_from(self.revision).map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        let crop = match (self.crop_x, self.crop_y, self.crop_width, self.crop_height) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(
                NormalizedRect::new(x, y, width, height)
                    .map_err(|_| CatalogError::MalformedGeometry(asset_id))?,
            ),
            _ => return Err(CatalogError::MalformedGeometry(asset_id)),
        };
        let edit = GeometryEdit {
            quarter_turns,
            flip_horizontal: database_boolean(self.flip_horizontal, asset_id)?,
            flip_vertical: database_boolean(self.flip_vertical, asset_id)?,
            straighten_degrees: self.straighten_degrees,
            crop,
            revision,
        };
        edit.validate()
            .map_err(|_| CatalogError::MalformedGeometry(asset_id))?;
        Ok(edit)
    }
}

fn save_geometry_edit_in_transaction(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    edit: &GeometryEdit,
    updated_at: i64,
) -> Result<(), CatalogError> {
    edit.validate()?;
    let revision = sqlite_integer(edit.revision, "geometry revision")?;
    let (crop_x, crop_y, crop_width, crop_height) = edit.crop.map_or((None, None, None, None), |crop| {
        (Some(crop.x), Some(crop.y), Some(crop.width), Some(crop.height))
    });

    let updated = transaction.execute(
        "UPDATE assets
         SET geometry_revision = ?1, updated_at = ?2
         WHERE id = ?3",
        params![revision, updated_at, asset_id],
    )?;
    if updated == 0 {
        return Err(CatalogError::AssetNotFound(asset_id));
    }

    transaction.execute(
        "INSERT INTO geometry_edits (
           asset_id, quarter_turns, flip_horizontal, flip_vertical,
           straighten_degrees, crop_x, crop_y, crop_width, crop_height,
           revision, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(asset_id) DO UPDATE SET
           quarter_turns = excluded.quarter_turns,
           flip_horizontal = excluded.flip_horizontal,
           flip_vertical = excluded.flip_vertical,
           straighten_degrees = excluded.straighten_degrees,
           crop_x = excluded.crop_x,
           crop_y = excluded.crop_y,
           crop_width = excluded.crop_width,
           crop_height = excluded.crop_height,
           revision = excluded.revision,
           updated_at = excluded.updated_at",
        params![
            asset_id,
            i64::from(edit.quarter_turns),
            bool_as_integer(edit.flip_horizontal),
            bool_as_integer(edit.flip_vertical),
            edit.straighten_degrees,
            crop_x,
            crop_y,
            crop_width,
            crop_height,
            revision,
            updated_at
        ],
    )?;
    Ok(())
}

fn ensure_parent_directory(database_path: &Path) -> Result<(), CatalogError> {
    if let Some(parent) = database_path.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn configure_connection(connection: &Connection, enable_wal: bool) -> Result<(), CatalogError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA wal_autocheckpoint = 1000;",
    )?;

    if enable_wal {
        let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativePathMigrationStep {
    NativeBackfill,
    NativeReplacement,
    SnapshotBackfill,
    SnapshotReplacement,
}

fn apply_migrations(connection: &mut Connection, enable_fts5: bool) -> Result<(), CatalogError> {
    apply_migrations_with_hook(connection, enable_fts5, &mut |_| Ok(()))
}

fn apply_migrations_with_hook(
    connection: &mut Connection,
    enable_fts5: bool,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version INTEGER PRIMARY KEY NOT NULL,
           applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
         ) STRICT;",
    )?;

    apply_migration(
        connection,
        CORE_MIGRATION_VERSION,
        include_str!("../migrations/0001_core.sql"),
    )?;

    if enable_fts5 {
        apply_migration(
            connection,
            FTS5_MIGRATION_VERSION,
            include_str!("../migrations/0002_fts5.sql"),
        )?;
    }

    apply_migration(
        connection,
        BROWSE_MIGRATION_VERSION,
        include_str!("../migrations/0003_browse.sql"),
    )?;
    apply_migration(
        connection,
        SEARCH_JOIN_MIGRATION_VERSION,
        include_str!("../migrations/0004_search_join.sql"),
    )?;
    apply_migration(
        connection,
        SEARCH_LAYOUT_MIGRATION_VERSION,
        include_str!("../migrations/0005_search_layout.sql"),
    )?;
    apply_migration(
        connection,
        SCAN_LEASE_MIGRATION_VERSION,
        include_str!("../migrations/0006_scan_leases.sql"),
    )?;
    apply_native_path_migration(connection, hook)?;
    apply_snapshot_staging_migration(connection, hook)?;

    Ok(())
}

fn apply_native_path_migration(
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

fn apply_snapshot_staging_migration(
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
        transaction.execute(
            "UPDATE roots
             SET path_key = ?2,
                 path_display = ?3,
                 path_key_verified = ?4
             WHERE id = ?1",
            params![
                root_id,
                key.as_ref().filter(|_| verified).map(NativePathKey::as_blob),
                legacy_path,
                bool_as_integer(verified),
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

fn apply_migration(connection: &mut Connection, version: i64, sql: &str) -> Result<(), CatalogError> {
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
fn current_schema_version(connection: &Connection) -> Result<i64, CatalogError> {
    connection
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(CatalogError::from)
}

fn sqlite_integer(value: u64, field: &'static str) -> Result<i64, CatalogError> {
    i64::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field })
}

fn sqlite_usize(value: usize, field: &'static str) -> Result<i64, CatalogError> {
    i64::try_from(value).map_err(|_| CatalogError::IntegerOverflow { field })
}

fn bool_as_integer(value: bool) -> i64 {
    i64::from(value)
}

const fn database_boolean(value: i64, asset_id: Uuid) -> Result<bool, CatalogError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CatalogError::MalformedGeometry(asset_id)),
    }
}

fn path_to_database_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        AssetClassificationUpdate, AssetLocationRecord, AssetRecord, BROWSE_MIGRATION_VERSION,
        CORE_MIGRATION_VERSION, CURRENT_SCHEMA_VERSION, CacheEntryRecord, CatalogError, CatalogStore,
        CatalogStoreConfig, FTS5_MIGRATION_VERSION, NativePathMigrationStep, RootRecord,
        SCAN_LEASE_MIGRATION_VERSION, SearchDocument, apply_migration, apply_migrations_with_hook,
        apply_native_path_migration, configure_connection,
    };
    use atlas_geometry_core::{GeometryEdit, NormalizedRect};
    use atlas_library_scanner::{ObservedPath, ScanReport, ScannedAsset};
    use atlas_native_path_key::NativePathKey;
    use rusqlite::{Connection, OptionalExtension, params};
    use std::path::{Path, PathBuf};
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use uuid::Uuid;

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
        let root_path = Path::new("/benchmark");
        let root_path_key = NativePathKey::from_absolute_path(root_path)?;
        let assets = (0..asset_count)
            .map(|index| {
                let relative_path = format!("batch/image-{index:06}.jpg");
                let file_name = format!("image-{index:06}.jpg");
                let relative_path_key = NativePathKey::from_relative_path(Path::new(&relative_path))?;
                let absolute_path = format!("/benchmark/{relative_path}");
                Ok(ScannedAsset {
                    asset_id: Uuid::from_u128(index as u128 + 10),
                    root_id,
                    absolute_path_key: NativePathKey::from_absolute_path(Path::new(&absolute_path))?,
                    absolute_path_display: absolute_path.clone(),
                    relative_path_key,
                    relative_path_display: relative_path.clone(),
                    absolute_path,
                    relative_path,
                    file_name,
                    media_type: "image/jpeg".to_owned(),
                    width: 6_000,
                    height: 4_000,
                    byte_size: 2_000_000,
                    modified_at_ms: 1,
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
            })
            .collect();
        Ok(ScanReport {
            scan_id: Uuid::from_u128(scan_number),
            root_id,
            root_path_key,
            root_path_display: root_path.display().to_string(),
            root_path: "/benchmark".to_owned(),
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
        Ok(())
    }

    #[test]
    fn initializes_full_schema_and_searches_assets() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();

        store.upsert_root(&RootRecord {
            id: root_id,
            path: PathBuf::from("/library"),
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
    fn browse_search_is_root_scoped_paged_and_preserves_layout_indices() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let primary_root = Uuid::new_v4();
        let other_root = Uuid::new_v4();
        for (id, path) in [(primary_root, "/primary"), (other_root, "/other")] {
            store.upsert_root(&RootRecord {
                id,
                path: PathBuf::from(path),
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
        assert!(empty.assets.is_empty());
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
        let page = store.search_browse_assets(root_id, "archive", 0, 20)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].asset.asset_id, asset_id);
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
        let (location_id_after, key_len_after, display_after, verified_after): (Uuid, i64, String, i64) =
            store.connection.query_row(
                "SELECT location_id, length(relative_path_key), relative_path_display, path_key_verified
                 FROM asset_locations WHERE root_id = ?1 AND relative_path = 'observed.png'",
                [root_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        assert_eq!(location_id_after, observed_location_id);
        assert!(key_len_after > 0);
        assert_eq!(display_after, "observed.png");
        assert_eq!(verified_after, 1);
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
    fn native_path_backfill_never_commits_colliding_platform_keys() -> Result<(), Box<dyn std::error::Error>>
    {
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
                   'asset_locations_root_layout_idx', 'asset_locations_root_display_layout_idx',
                   'roots_native_path_key_unique',
                   'scan_observations_scan_file_id_key_idx'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            6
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
        let first =
            ScanSession::start_with_id(directory.path(), ScanOptions::default(), Uuid::from_u128(0x601))?;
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
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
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
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "preview-key".to_owned(),
            asset_id: asset.asset_id,
            representation: "preview".to_owned(),
            lod: 320,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("previews/preview.rgba"),
            byte_size: 320,
            last_accessed_at: 20,
            created_at: 10,
        })?;

        let page = store.list_browse_assets(report.root_id, 0, 100)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].file_name, "coast.png");
        let preview_path = Path::new("previews/preview.rgba");
        assert_eq!(
            page.assets[0].preview_cache_path.as_deref(),
            Some("previews/preview.rgba")
        );
        assert!(store.update_asset_classification(asset.asset_id, 5, true, Some("yellow"), 40,)?);
        let classified = store.list_browse_assets(report.root_id, 0, 100)?;
        assert_eq!(classified.assets[0].rating, 5);
        assert!(classified.assets[0].favorite);
        assert_eq!(classified.assets[0].label.as_deref(), Some("yellow"));
        assert!(store.cache_entry_is_current(asset.asset_id, "preview", preview_path)?);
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
            last_accessed_at: 5,
            created_at: 4,
        })?;
        let cache_entries = store.list_cache_entries_lru("preview")?;
        assert_eq!(cache_entries.len(), 2);
        assert_eq!(cache_entries[0].cache_key, "older-preview-key");
        assert!(store.remove_cache_entry_by_key("older-preview-key")?);
        assert!(store.remove_cache_entry(asset.asset_id, "preview", preview_path)?);
        assert!(!store.cache_entry_is_current(asset.asset_id, "preview", preview_path)?);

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
    fn commits_scan_batches_before_final_location_reconciliation() -> Result<(), Box<dyn std::error::Error>> {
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
        assert_eq!(visible_mid_scan.total, 4);
        assert!(
            visible_mid_scan
                .assets
                .iter()
                .any(|asset| asset.relative_path == "00-new.png")
        );
        while let Some(batch) = session.next_batch(1) {
            store.apply_scan_batch_at(&batch, 102, 1_002)?;
        }
        let completion = session.finish()?;
        let summary = store.complete_scan_at(&completion, 103)?;

        assert_eq!(summary.discovered_count, 3);
        assert_eq!(summary.removed_location_count, 1);
        let reconciled = store.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(reconciled.total, 3);
        assert!(
            !reconciled
                .assets
                .iter()
                .any(|asset| asset.relative_path == "image-0.png")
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
    fn abandoned_scan_lease_fences_old_owner_and_allows_takeover_retry()
    -> Result<(), Box<dyn std::error::Error>> {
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
        let summary = store.complete_scan_at(&second.finish()?, 152)?;
        assert_eq!(summary.root_id, retry_batch.progress.root_id);
        assert_eq!(summary.discovered_count, 1);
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
        let summary = store.complete_scan(&completion)?;
        assert_eq!(summary.discovered_count, 1);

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
    fn heartbeat_never_revives_a_lease_expired_by_a_contending_writer()
    -> Result<(), Box<dyn std::error::Error>> {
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
        let summary = store.complete_scan_at(&retry.finish()?, 140)?;
        assert_eq!(summary.removed_location_count, 1);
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
}
