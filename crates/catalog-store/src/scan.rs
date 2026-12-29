//! Scan lifecycle: leases, batches, reconciliation of observed paths and completion.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use atlas_library_scanner::{ScanBatch, ScanCompletion, ScanReport, ScannedAsset};
use atlas_native_file_id::NativeFileIdKey;
use atlas_native_path_key::{NativePathKey, NativePathKeyError, NativePathKind};
use atlas_reconciliation_core::{
    AssetId as PlannerAssetId, AssetTarget, ExistingLocation as PlannerExistingLocation, FileIdDisposition,
    FileIdKey as PlannerFileIdKey, LocationId as PlannerLocationId, NewAssetToken,
    Observation as PlannerObservation, PathKey as PlannerPathKey, ReconciliationAction, ReconciliationError,
    ReconciliationPlan, plan_conservative_merge, plan_reconciliation,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, capture_dates, storage::native_root_storage_key, storage::sqlite_integer,
    storage::sqlite_usize,
};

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
    pub root_id: Uuid,
    pub recovered_scan_id: Option<Uuid>,
}

impl CatalogStore {
    /// Applies one scanner report atomically to the catalogue.
    ///
    /// # Errors
    ///
    /// Returns an error when a count exceeds `SQLite`'s range or any transaction operation fails.
    pub fn apply_scan_report(&mut self, report: &ScanReport) -> Result<ScanApplySummary, CatalogError> {
        let transaction = self.connection.transaction()?;
        let durable_root_id = resolve_scan_root_in_transaction(
            &transaction,
            report.root_id,
            &report.root_path_key,
            report.root_file_id_key.as_ref(),
            &report.root_path_display,
            report.started_at_ms,
        )?;

        for scanned in &report.assets {
            let mut scanned = scanned.clone();
            scanned.root_id = durable_root_id;
            upsert_scanned_asset_in_transaction(
                &transaction,
                &scanned,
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
            durable_root_id,
            report.scan_id,
            &report.observed_paths,
        )?;

        let removed_location_count = if report.reconciliation_safe {
            reconcile_stale_locations_in_transaction(
                &transaction,
                durable_root_id,
                report.scan_id,
                report.completed_at_ms,
            )?
        } else {
            0
        };
        transaction.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count,
               last_completed_scan_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(root_id) DO UPDATE SET
               last_scan_started_at = excluded.last_scan_started_at,
               last_scan_completed_at = excluded.last_scan_completed_at,
               discovered_count = excluded.discovered_count,
               issue_count = excluded.issue_count,
               last_completed_scan_id = excluded.last_completed_scan_id",
            params![
                durable_root_id,
                report.started_at_ms,
                report.completed_at_ms,
                sqlite_usize(report.discovered_count, "discovered count")?,
                sqlite_usize(report.issues.len(), "issue count")?,
                // The legacy whole-report path cannot refresh exact fingerprints for observed
                // decode failures. Only staged `complete_scan` publishes an authoritative scan.
                Option::<Uuid>::None,
            ],
        )?;
        transaction.commit()?;

        Ok(ScanApplySummary {
            root_id: durable_root_id,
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
        self.begin_scan_with_depth(
            progress,
            lease_duration_ms,
            atlas_library_scanner::ScanDepth::Recursive,
        )
    }

    /// Claims a scan lease with an explicit filesystem scope.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid lease window, a concurrent live scan, or a failed transaction.
    pub fn begin_scan_with_depth(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        lease_duration_ms: i64,
        scan_depth: atlas_library_scanner::ScanDepth,
    ) -> Result<ScanClaim, CatalogError> {
        self.begin_bound_scan_with_depth(progress, lease_duration_ms, scan_depth, None)
    }

    /// Claims a scan only if the admitted directory still has the expected source identity.
    ///
    /// # Errors
    /// Returns the usual scan claim errors, or rolls back if the directory was replaced.
    pub fn begin_source_scan_with_depth(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        lease_duration_ms: i64,
        scan_depth: atlas_library_scanner::ScanDepth,
        expected_root_id: Uuid,
    ) -> Result<ScanClaim, CatalogError> {
        self.begin_bound_scan_with_depth(progress, lease_duration_ms, scan_depth, Some(expected_root_id))
    }

    fn begin_bound_scan_with_depth(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        lease_duration_ms: i64,
        scan_depth: atlas_library_scanner::ScanDepth,
        expected_root_id: Option<Uuid>,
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
        if let Some(expected) = expected_root_id
            && claim.root_id != expected
        {
            return Err(CatalogError::SourceScanIdentityChanged(expected));
        }
        persist_scan_depth_in_transaction(&transaction, claim.root_id, progress.scan_id, scan_depth)?;
        transaction.commit()?;
        Ok(claim)
    }

    #[cfg(test)]
    pub(crate) fn begin_scan_at(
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
        persist_scan_depth_in_transaction(
            &transaction,
            claim.root_id,
            progress.scan_id,
            atlas_library_scanner::ScanDepth::Recursive,
        )?;
        transaction.commit()?;
        Ok(claim)
    }

    #[cfg(test)]
    pub(crate) fn begin_scan_at_with_depth(
        &mut self,
        progress: &atlas_library_scanner::ScanProgress,
        claimed_at_ms: i64,
        lease_expires_at_ms: i64,
        scan_depth: atlas_library_scanner::ScanDepth,
    ) -> Result<ScanClaim, CatalogError> {
        if lease_expires_at_ms <= claimed_at_ms {
            return Err(CatalogError::InvalidScanLease);
        }
        let transaction = self.connection.transaction()?;
        let claim = begin_scan_in_transaction(&transaction, progress, claimed_at_ms, lease_expires_at_ms)?;
        persist_scan_depth_in_transaction(&transaction, claim.root_id, progress.scan_id, scan_depth)?;
        transaction.commit()?;
        Ok(claim)
    }

    /// Stages one bounded scanner batch without mutating catalogue assets, locations, or FTS.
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
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let disposition = classify_live_scan_batch_in_transaction(&transaction, batch)?;
        let staged_count = apply_scan_batch_in_transaction(&transaction, batch)?;
        match disposition {
            ScanBatchDisposition::New => {
                renew_scan_lease_live_in_transaction(&transaction, &batch.progress, lease_duration_ms)?;
            }
            ScanBatchDisposition::Replay => {
                heartbeat_scan_live_in_transaction(
                    &transaction,
                    batch.progress.root_id,
                    batch.progress.scan_id,
                    lease_duration_ms,
                )?;
            }
        }
        extend_scan_lease_before_commit_in_transaction(
            &transaction,
            batch.progress.root_id,
            batch.progress.scan_id,
            lease_duration_ms,
        )?;
        transaction.commit()?;
        Ok(staged_count)
    }

    #[cfg(test)]
    pub(crate) fn apply_scan_batch_at(
        &mut self,
        batch: &ScanBatch,
        renewed_at_ms: i64,
        lease_expires_at_ms: i64,
    ) -> Result<usize, CatalogError> {
        if lease_expires_at_ms <= renewed_at_ms {
            return Err(CatalogError::InvalidScanLease);
        }
        let transaction = self.connection.transaction()?;
        let disposition = classify_scan_batch_at_in_transaction(&transaction, batch, renewed_at_ms)?;
        let staged_count = apply_scan_batch_in_transaction(&transaction, batch)?;
        match disposition {
            ScanBatchDisposition::New => {
                renew_scan_lease_in_transaction(
                    &transaction,
                    &batch.progress,
                    renewed_at_ms,
                    lease_expires_at_ms,
                )?;
            }
            ScanBatchDisposition::Replay => {
                heartbeat_scan_at_in_transaction(
                    &transaction,
                    batch.progress.root_id,
                    batch.progress.scan_id,
                    renewed_at_ms,
                    lease_expires_at_ms,
                )?;
            }
        }
        transaction.commit()?;
        Ok(staged_count)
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
    pub(crate) fn complete_scan_at(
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
    pub(crate) fn heartbeat_scan_at(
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
}

pub fn resolve_scan_root_in_transaction(
    transaction: &Transaction<'_>,
    provisional_root_id: Uuid,
    root_path_key: &NativePathKey,
    root_file_id_key: Option<&NativeFileIdKey>,
    root_path_display: &str,
    started_at_ms: i64,
) -> Result<Uuid, CatalogError> {
    if root_path_key.kind() != NativePathKind::Absolute {
        return Err(CatalogError::NativePath(NativePathKeyError::KindMismatch {
            expected: NativePathKind::Absolute,
            actual: root_path_key.kind(),
        }));
    }
    let exact = transaction
        .query_row(
            "SELECT id, directory_file_id_key
             FROM roots WHERE path_key = ?1 AND path_key_verified = 1",
            [root_path_key.as_blob()],
            |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
        )
        .optional()?;
    if let Some((root_id, stored_file_id_blob)) = exact {
        let stored_file_id = stored_file_id_blob
            .as_deref()
            .map(NativeFileIdKey::try_from_blob)
            .transpose()?;
        let identity_changed = stored_file_id
            .as_ref()
            .zip(root_file_id_key)
            .is_some_and(|(stored, observed)| stored != observed);
        if !identity_changed {
            transaction.execute(
                "UPDATE roots
                 SET path_display = ?1,
                     directory_file_id_key = COALESCE(directory_file_id_key, ?2)
                 WHERE id = ?3",
                params![
                    root_path_display,
                    root_file_id_key.map(NativeFileIdKey::as_blob),
                    root_id,
                ],
            )?;
            return Ok(root_id);
        }
        transaction.execute(
            "UPDATE roots SET path_key = NULL, path_key_verified = 0 WHERE id = ?1",
            [root_id],
        )?;
    }

    if let Some(root_file_id_key) = root_file_id_key {
        let matching_ids = {
            let mut statement = transaction
                .prepare("SELECT id FROM roots WHERE directory_file_id_key = ?1 ORDER BY id LIMIT 2")?;
            statement
                .query_map([root_file_id_key.as_blob()], |row| row.get::<_, Uuid>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        match matching_ids.as_slice() {
            [root_id] => {
                transaction.execute(
                    "UPDATE roots
                     SET path_key = ?1, path_display = ?2, path_key_verified = 1
                     WHERE id = ?3",
                    params![root_path_key.as_blob(), root_path_display, root_id],
                )?;
                return Ok(*root_id);
            }
            [] => {}
            _ => return Err(CatalogError::AmbiguousRootIdentity),
        }
    }

    let provisional_id_is_available = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM roots WHERE id = ?1)",
        [provisional_root_id],
        |row| row.get::<_, i64>(0),
    )? == 0;
    let root_id = if provisional_id_is_available {
        provisional_root_id
    } else {
        Uuid::new_v4()
    };
    transaction.execute(
        "INSERT INTO roots (
           id, path, path_key, path_display, directory_file_id_key,
           path_key_verified, volume_id, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, 1, NULL, ?6)",
        params![
            root_id,
            native_root_storage_key(root_id),
            root_path_key.as_blob(),
            root_path_display,
            root_file_id_key.map(NativeFileIdKey::as_blob),
            started_at_ms,
        ],
    )?;
    Ok(root_id)
}

fn begin_scan_in_transaction(
    transaction: &Transaction<'_>,
    progress: &atlas_library_scanner::ScanProgress,
    claimed_at_ms: i64,
    lease_expires_at_ms: i64,
) -> Result<ScanClaim, CatalogError> {
    let root_id = resolve_scan_root_in_transaction(
        transaction,
        progress.root_id,
        &progress.root_path_key,
        progress.root_file_id_key.as_ref(),
        &progress.root_path_display,
        progress.started_at_ms,
    )?;
    let active = transaction
        .query_row(
            "SELECT scan_id, lease_expires_at
             FROM active_root_scans
             WHERE root_id = ?1",
            [root_id],
            |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    if let Some((scan_id, active_expiry)) = active
        && scan_id != progress.scan_id
        && active_expiry > claimed_at_ms
    {
        return Err(CatalogError::ScanAlreadyRunning {
            root_id,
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
            params![root_id, recovered_scan_id],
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
            root_id,
            progress.scan_id,
            progress.started_at_ms,
            lease_expires_at_ms,
            sqlite_usize(progress.processed_count, "scan processed count")?,
            sqlite_usize(progress.total_count, "scan total count")?,
            sqlite_usize(progress.discovered_count, "scan discovered count")?,
            sqlite_usize(progress.issue_count, "scan issue count")?,
        ],
    )?;
    capture_dates::begin_in_transaction(transaction)?;
    Ok(ScanClaim {
        root_id,
        recovered_scan_id,
    })
}

fn persist_scan_depth_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    scan_depth: atlas_library_scanner::ScanDepth,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
        "UPDATE active_root_scans SET scan_depth = ?1 WHERE root_id = ?2 AND scan_id = ?3",
        params![scan_depth.as_str(), root_id, scan_id],
    )?;
    if updated != 1 {
        return Err(CatalogError::ScanLeaseLost { root_id, scan_id });
    }
    Ok(())
}

fn filter_existing_for_scan_depth(
    existing: Vec<ExistingReconciliationRow>,
    scan_depth: atlas_library_scanner::ScanDepth,
) -> Vec<ExistingReconciliationRow> {
    existing
        .into_iter()
        .filter(|row| location_in_scan_depth(row, scan_depth))
        .collect()
}

fn location_in_scan_depth(
    row: &ExistingReconciliationRow,
    scan_depth: atlas_library_scanner::ScanDepth,
) -> bool {
    match scan_depth {
        atlas_library_scanner::ScanDepth::Recursive => true,
        // The path was released when the file left. Its file identity can still return
        // to this folder. A nested file that is still present keeps its path and stays out.
        atlas_library_scanner::ScanDepth::Direct => row.path_key.as_deref().map_or_else(
            || row.file_id_key.is_some(),
            |blob| {
                NativePathKey::from_blob(Box::<[u8]>::from(blob))
                    .ok()
                    .and_then(|key| key.relative_component_count().ok())
                    == Some(1)
            },
        ),
    }
}

fn apply_scan_batch_in_transaction(
    transaction: &Transaction<'_>,
    batch: &ScanBatch,
) -> Result<usize, CatalogError> {
    let mut decoded_by_path = HashMap::with_capacity(batch.assets.len());
    let observed_path_keys = batch
        .observed_path_keys
        .iter()
        .map(|observation| observation.relative_path_key.as_blob().to_vec())
        .collect::<HashSet<_>>();
    for scanned in &batch.assets {
        let key = scanned.relative_path_key.as_blob().to_vec();
        if !observed_path_keys.contains(&key) {
            return Err(CatalogError::ScanAssetWithoutObservation {
                scan_id: batch.progress.scan_id,
            });
        }
        if decoded_by_path.insert(key, scanned).is_some() {
            return Err(CatalogError::ConflictingScanObservation {
                scan_id: batch.progress.scan_id,
            });
        }
    }

    capture_dates::stage_in_transaction(transaction, batch.progress.scan_id, &batch.assets)?;
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_scan_observations (
           relative_path_key BLOB PRIMARY KEY NOT NULL,
           relative_path_display TEXT NOT NULL,
           file_id_key BLOB,
           byte_size INTEGER NOT NULL,
           modified_at INTEGER NOT NULL,
           modified_at_seconds INTEGER NOT NULL,
           modified_at_nanoseconds INTEGER NOT NULL CHECK(modified_at_nanoseconds BETWEEN 0 AND 999999999),
           media_type TEXT,
           width INTEGER,
           height INTEGER
         ) WITHOUT ROWID;
         DELETE FROM pending_scan_observations;",
    )?;
    let mut pending_count = 0_usize;
    let mut staged_path_keys = HashSet::with_capacity(batch.observed_path_keys.len());
    {
        let mut stage = transaction.prepare_cached(
            "INSERT INTO pending_scan_observations (
               relative_path_key, relative_path_display, file_id_key, byte_size, modified_at,
               modified_at_seconds, modified_at_nanoseconds, media_type, width, height
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for observation in &batch.observed_path_keys {
            let key = observation.relative_path_key.as_blob().to_vec();
            if !staged_path_keys.insert(key.clone()) {
                return Err(CatalogError::ConflictingScanObservation {
                    scan_id: batch.progress.scan_id,
                });
            }
            let decoded = decoded_by_path.get(&key).copied();
            if let Some(decoded) = decoded
                && (decoded.relative_path_display != observation.relative_path_display
                    || decoded.file_id_key != observation.file_id_key
                    || decoded.byte_size != observation.byte_size
                    || decoded.modified_at_ms != observation.modified_at_ms
                    || decoded.modified_at_seconds != observation.modified_at_seconds
                    || decoded.modified_at_nanoseconds != observation.modified_at_nanoseconds)
            {
                return Err(CatalogError::ConflictingScanObservation {
                    scan_id: batch.progress.scan_id,
                });
            }
            let (media_type, width, height) = decoded.map_or((None, None, None), |asset| {
                (
                    Some(asset.media_type.as_str()),
                    Some(i64::from(asset.width)),
                    Some(i64::from(asset.height)),
                )
            });
            stage.execute(params![
                key,
                observation.relative_path_display,
                observation.file_id_key.as_ref().map(NativeFileIdKey::as_blob),
                sqlite_integer(observation.byte_size, "observed byte size")?,
                observation.modified_at_ms,
                observation.modified_at_seconds,
                i64::from(observation.modified_at_nanoseconds),
                media_type,
                width,
                height,
            ])?;
            pending_count = pending_count.saturating_add(1);
        }
    }

    let conflicts = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1
           FROM pending_scan_observations pending
           JOIN scan_observations existing
             ON existing.scan_id = ?1
            AND existing.relative_path_key = pending.relative_path_key
           WHERE existing.root_id IS NOT ?2
              OR existing.relative_path_display IS NOT pending.relative_path_display
              OR existing.file_id_key IS NOT pending.file_id_key
              OR existing.byte_size IS NOT pending.byte_size
              OR existing.modified_at IS NOT pending.modified_at
              OR existing.modified_at_seconds IS NOT pending.modified_at_seconds
              OR existing.modified_at_nanoseconds IS NOT pending.modified_at_nanoseconds
              OR existing.media_type IS NOT pending.media_type
              OR existing.width IS NOT pending.width
              OR existing.height IS NOT pending.height
         )",
        params![batch.progress.scan_id, batch.progress.root_id],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if conflicts {
        return Err(CatalogError::ConflictingScanObservation {
            scan_id: batch.progress.scan_id,
        });
    }
    transaction.execute(
        "INSERT INTO scan_observations (
           root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
           byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds,
           media_type, width, height
         ) SELECT ?1, ?2, relative_path_key, relative_path_display, file_id_key,
                  byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds,
                  media_type, width, height
           FROM pending_scan_observations
           WHERE TRUE
           ON CONFLICT(scan_id, relative_path_key) DO NOTHING",
        params![batch.progress.root_id, batch.progress.scan_id],
    )?;
    Ok(pending_count)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanBatchDisposition {
    New,
    Replay,
}

fn classify_live_scan_batch_in_transaction(
    transaction: &Transaction<'_>,
    batch: &ScanBatch,
) -> Result<ScanBatchDisposition, CatalogError> {
    let active = transaction
        .query_row(
            "SELECT processed_count, total_count, discovered_count, issue_count
             FROM active_root_scans
             WHERE root_id = ?1
               AND scan_id = ?2
               AND lease_expires_at > CAST(unixepoch('subsec') * 1000 AS INTEGER)",
            params![batch.progress.root_id, batch.progress.scan_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or(CatalogError::ScanLeaseLost {
            root_id: batch.progress.root_id,
            scan_id: batch.progress.scan_id,
        })?;
    classify_scan_batch_progress(active, batch)
}

#[cfg(test)]
fn classify_scan_batch_at_in_transaction(
    transaction: &Transaction<'_>,
    batch: &ScanBatch,
    observed_at_ms: i64,
) -> Result<ScanBatchDisposition, CatalogError> {
    let active = transaction
        .query_row(
            "SELECT processed_count, total_count, discovered_count, issue_count
             FROM active_root_scans
             WHERE root_id = ?1 AND scan_id = ?2 AND lease_expires_at > ?3",
            params![batch.progress.root_id, batch.progress.scan_id, observed_at_ms],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or(CatalogError::ScanLeaseLost {
            root_id: batch.progress.root_id,
            scan_id: batch.progress.scan_id,
        })?;
    classify_scan_batch_progress(active, batch)
}

fn classify_scan_batch_progress(
    active: (i64, i64, i64, i64),
    batch: &ScanBatch,
) -> Result<ScanBatchDisposition, CatalogError> {
    let (processed, total, discovered, issues) = active;
    let to_usize = |value| {
        usize::try_from(value).map_err(|_| CatalogError::ScanBatchProgressConflict {
            scan_id: batch.progress.scan_id,
        })
    };
    let processed = to_usize(processed)?;
    let total = to_usize(total)?;
    let discovered = to_usize(discovered)?;
    let issues = to_usize(issues)?;
    let progress = &batch.progress;
    if progress.total_count != total
        || batch.start_processed_count > progress.processed_count
        || progress.processed_count > total
        || progress.discovered_count < discovered
        || progress.issue_count < issues
    {
        return Err(CatalogError::ScanBatchProgressConflict {
            scan_id: progress.scan_id,
        });
    }
    if batch.start_processed_count > processed {
        return Err(CatalogError::ScanBatchGap {
            scan_id: progress.scan_id,
        });
    }
    if batch.start_processed_count == processed {
        return Ok(ScanBatchDisposition::New);
    }
    if progress.processed_count <= processed {
        return Ok(ScanBatchDisposition::Replay);
    }
    Err(CatalogError::ScanBatchProgressConflict {
        scan_id: progress.scan_id,
    })
}

fn complete_scan_in_transaction(
    transaction: &Transaction<'_>,
    completion: &ScanCompletion,
) -> Result<ScanApplySummary, CatalogError> {
    let progress = &completion.progress;
    let active = transaction.query_row(
        "SELECT started_at, processed_count, total_count, discovered_count, issue_count
         FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
        params![progress.root_id, progress.scan_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        },
    )?;
    let expected = (
        progress.started_at_ms,
        sqlite_usize(progress.total_count, "scan total count")?,
        sqlite_usize(progress.total_count, "scan total count")?,
        sqlite_usize(progress.discovered_count, "scan discovered count")?,
        sqlite_usize(progress.issue_count, "scan issue count")?,
    );
    if active != expected {
        return Err(CatalogError::ScanBatchProgressConflict {
            scan_id: progress.scan_id,
        });
    }
    let staging_count: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
        params![progress.root_id, progress.scan_id],
        |row| row.get(0),
    )?;
    if completion.reconciliation_safe && staging_count != expected.1 {
        return Err(CatalogError::ScanBatchProgressConflict {
            scan_id: progress.scan_id,
        });
    }
    if !completion.reconciliation_safe && staging_count > expected.1 {
        return Err(CatalogError::ScanBatchProgressConflict {
            scan_id: progress.scan_id,
        });
    }

    let stored_depth: String = transaction.query_row(
        "SELECT scan_depth FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
        params![progress.root_id, progress.scan_id],
        |row| row.get(0),
    )?;
    if stored_depth != completion.scan_depth.as_str() {
        return Err(CatalogError::ScanScopeConflict {
            scan_id: progress.scan_id,
        });
    }

    let existing = filter_existing_for_scan_depth(
        load_existing_for_reconciliation(transaction, progress.root_id)?,
        completion.scan_depth,
    );
    let observations = load_staged_for_reconciliation(transaction, progress.root_id, progress.scan_id)?;
    let planner_existing = existing
        .iter()
        .map(|row| {
            Ok(PlannerExistingLocation {
                location_id: planner_location_id(row.location_id),
                asset_id: planner_asset_id(row.asset_id),
                path_key: row.path_key.clone().map(planner_path_key).transpose()?,
                file_id_key: row.file_id_key.clone().map(planner_file_id_key).transpose()?,
            })
        })
        .collect::<Result<Vec<_>, CatalogError>>()?;
    let planner_observations = observations
        .iter()
        .map(|row| {
            Ok(PlannerObservation {
                path_key: planner_path_key(row.path_key.clone())?,
                file_id_key: row.file_id_key.clone().map(planner_file_id_key).transpose()?,
            })
        })
        .collect::<Result<Vec<_>, CatalogError>>()?;
    let plan = if completion.reconciliation_safe {
        plan_reconciliation(&planner_existing, &planner_observations)?
    } else {
        plan_conservative_merge(&planner_existing, &planner_observations)?
    };
    let removed_location_count = apply_reconciliation_plan(
        transaction,
        progress.root_id,
        &existing,
        &observations,
        &plan,
        completion.reconciliation_safe,
        completion.completed_at_ms,
    )?;
    capture_dates::publish_in_transaction(
        transaction,
        progress.root_id,
        progress.scan_id,
        completion.completed_at_ms,
    )?;
    transaction.execute(
        "INSERT INTO root_scan_state (root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count,
           last_completed_scan_id, last_scan_depth)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(root_id) DO UPDATE SET last_scan_started_at=excluded.last_scan_started_at,
           last_scan_completed_at=excluded.last_scan_completed_at, discovered_count=excluded.discovered_count,
           issue_count=excluded.issue_count, last_completed_scan_id=excluded.last_completed_scan_id,
           last_scan_depth=excluded.last_scan_depth",
        params![
            progress.root_id,
            progress.started_at_ms,
            completion.completed_at_ms,
            expected.3,
            expected.4,
            completion.reconciliation_safe.then_some(progress.scan_id),
            completion.scan_depth.as_str()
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

/// The rows that form the planner's only view of a root.  Native key validation happens while
/// loading these rows, before the pure planner is called, so malformed durable data cannot be
/// mistaken for an opaque but valid identity.
#[derive(Debug)]
struct ExistingReconciliationRow {
    location_id: Uuid,
    asset_id: Uuid,
    path_key: Option<Vec<u8>>,
    file_id_key: Option<Vec<u8>>,
}

#[derive(Debug)]
struct StagedReconciliationRow {
    path_key: Vec<u8>,
    display: String,
    file_id_key: Option<Vec<u8>>,
    byte_size: i64,
    modified_at: i64,
    modified_at_seconds: i64,
    modified_at_nanoseconds: i64,
    media_type: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
}

fn load_existing_for_reconciliation(
    transaction: &Transaction<'_>,
    root_id: Uuid,
) -> Result<Vec<ExistingReconciliationRow>, CatalogError> {
    let mut statement = transaction.prepare_cached(
        "SELECT location_id, asset_id, relative_path_key, file_id_key
         FROM asset_locations WHERE root_id = ?1 ORDER BY location_id",
    )?;
    let rows = statement.query_map([root_id], |row| {
        Ok(ExistingReconciliationRow {
            location_id: row.get(0)?,
            asset_id: row.get(1)?,
            path_key: row.get(2)?,
            file_id_key: row.get(3)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CatalogError::from)
}

fn load_staged_for_reconciliation(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
) -> Result<Vec<StagedReconciliationRow>, CatalogError> {
    let mut statement = transaction.prepare_cached(
        "SELECT relative_path_key, relative_path_display, file_id_key, byte_size, modified_at,
                modified_at_seconds, modified_at_nanoseconds, media_type, width, height
         FROM scan_observations
         WHERE root_id = ?1 AND scan_id = ?2
         ORDER BY relative_path_key",
    )?;
    let rows = statement.query_map(params![root_id, scan_id], |row| {
        Ok(StagedReconciliationRow {
            path_key: row.get(0)?,
            display: row.get(1)?,
            file_id_key: row.get(2)?,
            byte_size: row.get(3)?,
            modified_at: row.get(4)?,
            modified_at_seconds: row.get(5)?,
            modified_at_nanoseconds: row.get(6)?,
            media_type: row.get(7)?,
            width: row.get(8)?,
            height: row.get(9)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CatalogError::from)
}

const fn planner_asset_id(id: Uuid) -> PlannerAssetId {
    PlannerAssetId::from_bytes(*id.as_bytes())
}

const fn planner_location_id(id: Uuid) -> PlannerLocationId {
    PlannerLocationId::from_bytes(*id.as_bytes())
}

const fn uuid_from_planner_asset(id: PlannerAssetId) -> Uuid {
    Uuid::from_bytes(*id.as_bytes())
}

const fn uuid_from_planner_location(id: PlannerLocationId) -> Uuid {
    Uuid::from_bytes(*id.as_bytes())
}

fn validate_relative_path_key(blob: &[u8]) -> Result<(), CatalogError> {
    let key = NativePathKey::from_blob(Box::<[u8]>::from(blob))?;
    if key.kind() != NativePathKind::Relative {
        return Err(CatalogError::NativePath(NativePathKeyError::KindMismatch {
            expected: NativePathKind::Relative,
            actual: key.kind(),
        }));
    }
    Ok(())
}

fn planner_path_key(blob: Vec<u8>) -> Result<PlannerPathKey, CatalogError> {
    validate_relative_path_key(&blob)?;
    PlannerPathKey::new(blob.into_boxed_slice()).map_err(CatalogError::from)
}

fn planner_file_id_key(blob: Vec<u8>) -> Result<PlannerFileIdKey, CatalogError> {
    NativeFileIdKey::try_from_blob(&blob)?;
    PlannerFileIdKey::new(blob.into_boxed_slice()).map_err(CatalogError::from)
}

#[allow(clippy::too_many_lines)] // The single transaction's ordered phases are its atomicity contract.
fn apply_reconciliation_plan(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    existing: &[ExistingReconciliationRow],
    observations: &[StagedReconciliationRow],
    plan: &ReconciliationPlan,
    reconciliation_safe: bool,
    completed_at_ms: i64,
) -> Result<usize, CatalogError> {
    let existing_by_location = existing
        .iter()
        .map(|row| (row.location_id, row))
        .collect::<HashMap<_, _>>();
    let existing_asset_ids = existing.iter().map(|row| row.asset_id).collect::<HashSet<_>>();
    let observation_by_path = observations
        .iter()
        .map(|row| (row.path_key.as_slice(), row))
        .collect::<HashMap<_, _>>();

    // Release moved keys first.  This is deliberately separate from the updates below:
    // a case-only rename or A<->B swap otherwise trips the partial native-key uniqueness index.
    let mut preserved_locations = HashSet::new();
    let mut locations_to_release = HashSet::new();
    let mut candidates_for_removal = HashSet::new();
    let mut replacement_previous = HashSet::new();
    for planned in &plan.observations {
        match &planned.action {
            ReconciliationAction::Unchanged { location_id, .. } => {
                preserved_locations.insert(uuid_from_planner_location(*location_id));
            }
            ReconciliationAction::Rename { location_id, .. } => {
                let location_id = uuid_from_planner_location(*location_id);
                preserved_locations.insert(location_id);
                locations_to_release.insert(location_id);
            }
            ReconciliationAction::DisplacedRename {
                displaced_location_id,
                location_id,
                ..
            } => {
                let location_id = uuid_from_planner_location(*location_id);
                preserved_locations.insert(location_id);
                locations_to_release.insert(location_id);
                candidates_for_removal.insert(uuid_from_planner_location(*displaced_location_id));
            }
            ReconciliationAction::Replacement {
                previous_location_id, ..
            } => {
                let previous = uuid_from_planner_location(*previous_location_id);
                candidates_for_removal.insert(previous);
                replacement_previous.insert(previous);
            }
            ReconciliationAction::Hardlink { .. } | ReconciliationAction::New { .. } => {}
        }
    }
    if reconciliation_safe {
        candidates_for_removal.extend(
            plan.stale_locations
                .iter()
                .copied()
                .map(uuid_from_planner_location),
        );
    }
    candidates_for_removal.retain(|location_id| !preserved_locations.contains(location_id));

    for location_id in &locations_to_release {
        transaction.execute(
            "UPDATE asset_locations SET relative_path_key = NULL, path_key_verified = 0
             WHERE root_id = ?1 AND location_id = ?2",
            params![root_id, location_id],
        )?;
    }
    let mut removed_location_count = 0;
    let mut presence_changed_assets = HashSet::<Uuid>::new();
    let mut search_changed_assets = HashSet::<Uuid>::new();
    for location_id in &candidates_for_removal {
        if !replacement_previous.contains(location_id)
            && transaction.query_row(
                "SELECT file_action_missing FROM asset_locations WHERE location_id = ?1",
                [location_id],
                |row| row.get::<_, bool>(0),
            )?
        {
            continue;
        }
        if let Some(row) = existing_by_location.get(location_id) {
            presence_changed_assets.insert(row.asset_id);
            search_changed_assets.insert(row.asset_id);
        }
        let keep_file_identity = existing_by_location
            .get(location_id)
            .is_some_and(|row| row.file_id_key.is_some())
            && !replacement_previous.contains(location_id);
        if keep_file_identity {
            removed_location_count += transaction.execute(
                "UPDATE asset_locations
                 SET relative_path_key = NULL, path_key_verified = 0
                 WHERE root_id = ?1 AND location_id = ?2 AND path_key_verified = 1",
                params![root_id, location_id],
            )?;
        } else {
            removed_location_count += transaction.execute(
                "DELETE FROM asset_locations WHERE root_id = ?1 AND location_id = ?2",
                params![root_id, location_id],
            )?;
        }
    }

    let mut new_assets = HashMap::<NewAssetToken, Uuid>::new();
    let mut inserted_new_assets = HashSet::<Uuid>::new();
    for planned in &plan.observations {
        let observation =
            observation_by_path
                .get(planned.path_key.as_bytes())
                .ok_or(CatalogError::Reconciliation(
                    ReconciliationError::DuplicateObservationPath,
                ))?;
        let (asset_id, existing_location, keep_file_id) = match &planned.action {
            ReconciliationAction::Unchanged {
                location_id,
                asset_id,
                file_id,
            } => (
                uuid_from_planner_asset(*asset_id),
                Some(uuid_from_planner_location(*location_id)),
                *file_id == FileIdDisposition::KeepExisting,
            ),
            ReconciliationAction::Rename {
                location_id,
                asset_id,
            }
            | ReconciliationAction::DisplacedRename {
                location_id,
                asset_id,
                ..
            } => (
                uuid_from_planner_asset(*asset_id),
                Some(uuid_from_planner_location(*location_id)),
                false,
            ),
            ReconciliationAction::Replacement { asset, .. } | ReconciliationAction::Hardlink { asset } => {
                (resolve_asset_target(asset, &mut new_assets), None, false)
            }
            ReconciliationAction::New { asset } => (
                *new_assets.entry(asset.clone()).or_insert_with(Uuid::new_v4),
                None,
                false,
            ),
        };
        if !existing_asset_ids.contains(&asset_id) && inserted_new_assets.insert(asset_id) {
            insert_reconciled_asset(transaction, asset_id, observation, completed_at_ms)?;
            search_changed_assets.insert(asset_id);
        } else if observation.media_type.is_some() {
            transaction.execute(
                "UPDATE assets SET media_type = ?2, width = ?3, height = ?4, missing = 0,
                 updated_at = ?5
                 WHERE id = ?1 AND (
                   media_type IS NOT ?2 OR width IS NOT ?3 OR height IS NOT ?4 OR missing != 0
                 )",
                params![
                    asset_id,
                    observation.media_type,
                    observation.width,
                    observation.height,
                    completed_at_ms
                ],
            )?;
        }
        if let Some(location_id) = existing_location {
            update_reconciled_location(
                transaction,
                location_id,
                asset_id,
                root_id,
                observation,
                keep_file_id,
                completed_at_ms,
            )?;
        } else {
            insert_reconciled_location(transaction, asset_id, root_id, observation, completed_at_ms)?;
        }
        if !matches!(&planned.action, ReconciliationAction::Unchanged { .. }) {
            search_changed_assets.insert(asset_id);
        }
    }
    update_reconciled_missing_state(transaction, &presence_changed_assets, completed_at_ms)?;
    refresh_reconciled_search_documents(transaction, root_id, &search_changed_assets)?;
    Ok(removed_location_count)
}

fn resolve_asset_target(target: &AssetTarget, new_assets: &mut HashMap<NewAssetToken, Uuid>) -> Uuid {
    match target {
        AssetTarget::Existing(asset_id) => uuid_from_planner_asset(*asset_id),
        AssetTarget::New(token) => *new_assets.entry(token.clone()).or_insert_with(Uuid::new_v4),
    }
}

fn insert_reconciled_asset(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    observation: &StagedReconciliationRow,
    now_ms: i64,
) -> Result<(), CatalogError> {
    let (media_type, width, height) = observation
        .media_type
        .as_ref()
        .map_or(("application/octet-stream", None, None), |media_type| {
            (media_type.as_str(), observation.width, observation.height)
        });
    transaction.execute(
        "INSERT INTO assets (id, content_hash, media_type, width, height, captured_at,
           rating, favorite, label, missing, geometry_revision, created_at, updated_at)
         VALUES (?1, NULL, ?2, ?3, ?4, NULL, 0, 0, NULL, 0, 0, ?5, ?5)",
        params![asset_id, media_type, width, height, now_ms],
    )?;
    Ok(())
}

fn update_reconciled_location(
    transaction: &Transaction<'_>,
    location_id: Uuid,
    asset_id: Uuid,
    root_id: Uuid,
    observation: &StagedReconciliationRow,
    keep_file_id: bool,
    now_ms: i64,
) -> Result<(), CatalogError> {
    let updated = if keep_file_id {
        transaction.execute(
            "UPDATE asset_locations SET asset_id = ?2, relative_path = ?3, relative_path_key = ?4,
               relative_path_display = ?5, path_key_verified = 1, byte_size = ?6, modified_at = ?7,
               modified_at_seconds = ?8, modified_at_nanoseconds = ?9,
               last_seen_at = ?10, asset_id_search = ?11, last_seen_scan_id = NULL, file_action_missing = 0
             WHERE root_id = ?1 AND location_id = ?12 AND (
               asset_id IS NOT ?2 OR relative_path IS NOT ?3 OR relative_path_key IS NOT ?4 OR
               relative_path_display IS NOT ?5 OR path_key_verified != 1 OR byte_size IS NOT ?6 OR
               modified_at IS NOT ?7 OR modified_at_seconds IS NOT ?8 OR
               modified_at_nanoseconds IS NOT ?9 OR asset_id_search IS NOT ?11 OR
               last_seen_scan_id IS NOT NULL OR file_action_missing != 0
             )",
            params![
                root_id,
                asset_id,
                observation.display,
                observation.path_key,
                observation.display,
                observation.byte_size,
                observation.modified_at,
                observation.modified_at_seconds,
                observation.modified_at_nanoseconds,
                now_ms,
                asset_id.to_string(),
                location_id
            ],
        )?
    } else {
        transaction.execute(
            "UPDATE asset_locations SET asset_id = ?2, relative_path = ?3, relative_path_key = ?4,
               relative_path_display = ?5, file_id = NULL, file_id_key = ?6, path_key_verified = 1, byte_size = ?7,
               modified_at = ?8, modified_at_seconds = ?9, modified_at_nanoseconds = ?10,
               last_seen_at = ?11, asset_id_search = ?12, last_seen_scan_id = NULL, file_action_missing = 0
             WHERE root_id = ?1 AND location_id = ?13 AND (
               asset_id IS NOT ?2 OR relative_path IS NOT ?3 OR relative_path_key IS NOT ?4 OR
               relative_path_display IS NOT ?5 OR file_id IS NOT NULL OR file_id_key IS NOT ?6 OR
               path_key_verified != 1 OR byte_size IS NOT ?7 OR modified_at IS NOT ?8 OR
               modified_at_seconds IS NOT ?9 OR modified_at_nanoseconds IS NOT ?10 OR
               asset_id_search IS NOT ?12 OR last_seen_scan_id IS NOT NULL OR file_action_missing != 0
             )",
            params![
                root_id,
                asset_id,
                observation.display,
                observation.path_key,
                observation.display,
                observation.file_id_key,
                observation.byte_size,
                observation.modified_at,
                observation.modified_at_seconds,
                observation.modified_at_nanoseconds,
                now_ms,
                asset_id.to_string(),
                location_id
            ],
        )?
    };
    if updated > 1 {
        return Err(CatalogError::IntegrityCheckFailed(
            "reconciliation updated more than one location for one identity".to_owned(),
        ));
    }
    Ok(())
}

fn insert_reconciled_location(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    root_id: Uuid,
    observation: &StagedReconciliationRow,
    now_ms: i64,
) -> Result<(), CatalogError> {
    transaction.execute(
        "INSERT INTO asset_locations (location_id, asset_id, root_id, relative_path, relative_path_key,
           relative_path_display, file_id, file_id_key, path_key_verified, byte_size, modified_at,
           modified_at_seconds, modified_at_nanoseconds, last_seen_at, asset_id_search, last_seen_scan_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?4, NULL, ?6, 1, ?7, ?8, ?9, ?10, ?11, ?12, NULL)",
        params![
            Uuid::new_v4(),
            asset_id,
            root_id,
            observation.display,
            observation.path_key,
            observation.file_id_key,
            observation.byte_size,
            observation.modified_at,
            observation.modified_at_seconds,
            observation.modified_at_nanoseconds,
            now_ms,
            asset_id.to_string()
        ],
    )?;
    Ok(())
}

fn update_reconciled_missing_state(
    transaction: &Transaction<'_>,
    affected_assets: &HashSet<Uuid>,
    now_ms: i64,
) -> Result<(), CatalogError> {
    for asset_id in affected_assets {
        transaction.execute(
            "UPDATE assets SET missing = NOT EXISTS(
               SELECT 1 FROM asset_locations
               WHERE asset_id = ?1 AND path_key_verified = 1 AND file_action_missing = 0
             ),
             updated_at = ?2
             WHERE id = ?1 AND missing != NOT EXISTS(
               SELECT 1 FROM asset_locations
               WHERE asset_id = ?1 AND path_key_verified = 1 AND file_action_missing = 0
             )",
            params![asset_id, now_ms],
        )?;
    }
    Ok(())
}

pub fn refresh_reconciled_search_documents(
    transaction: &Transaction<'_>,
    _root_id: Uuid,
    affected_assets: &HashSet<Uuid>,
) -> Result<(), CatalogError> {
    let fts_available = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'asset_search')",
        [],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if !fts_available || affected_assets.is_empty() {
        return Ok(());
    }
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS reconciliation_search_affected (
           asset_id BLOB PRIMARY KEY NOT NULL CHECK(length(asset_id) = 16)
         ) WITHOUT ROWID;
         CREATE TEMP TABLE IF NOT EXISTS reconciliation_search_backup (
           asset_id TEXT PRIMARY KEY NOT NULL, file_name TEXT NOT NULL, path TEXT NOT NULL,
           tags TEXT NOT NULL, metadata TEXT NOT NULL
         ) WITHOUT ROWID;
         CREATE TEMP TABLE IF NOT EXISTS reconciliation_search_canonical (
           asset_id BLOB PRIMARY KEY NOT NULL CHECK(length(asset_id) = 16),
           file_name TEXT NOT NULL, path TEXT NOT NULL
         ) WITHOUT ROWID;
         DELETE FROM reconciliation_search_affected;
         DELETE FROM reconciliation_search_backup;
         DELETE FROM reconciliation_search_canonical;",
    )?;
    {
        let mut stage = transaction
            .prepare_cached("INSERT INTO reconciliation_search_affected (asset_id) VALUES (?1)")?;
        for asset_id in affected_assets {
            stage.execute([asset_id])?;
        }
    }
    // SQLite's CAST(TEXT AS BLOB) is not UUID bytes, so use the canonical hex projection in the
    // set-based join.  This preserves user tags and metadata while refreshing only changed paths.
    transaction.execute(
        "INSERT OR IGNORE INTO reconciliation_search_backup (asset_id, file_name, path, tags, metadata)
         SELECT search.asset_id, search.file_name, search.path, search.tags, search.metadata
         FROM asset_search AS search
         WHERE replace(search.asset_id, '-', '') IN
               (SELECT lower(hex(asset_id)) FROM reconciliation_search_affected)",
        [],
    )?;
    transaction.execute(
        "DELETE FROM asset_search
         WHERE replace(asset_id, '-', '') IN
               (SELECT lower(hex(asset_id)) FROM reconciliation_search_affected)",
        [],
    )?;
    {
        let mut canonical_locations = transaction.prepare_cached(
            "WITH ranked_locations AS (
               SELECT l.asset_id, COALESCE(l.relative_path_display, l.relative_path) AS path,
                      row_number() OVER (
                        PARTITION BY l.asset_id
                        ORDER BY l.root_id, l.relative_path_key, l.location_id
                      ) AS rank
               FROM asset_locations AS l
               JOIN reconciliation_search_affected AS affected ON affected.asset_id = l.asset_id
               WHERE l.path_key_verified = 1
             )
             SELECT asset_id, path FROM ranked_locations WHERE rank = 1",
        )?;
        let rows = canonical_locations
            .query_map([], |row| Ok((row.get::<_, Uuid>(0)?, row.get::<_, String>(1)?)))?;
        let mut canonical = transaction.prepare_cached(
            "INSERT INTO reconciliation_search_canonical (asset_id, file_name, path)
             VALUES (?1, ?2, ?3)",
        )?;
        for row in rows {
            let (asset_id, path) = row?;
            let file_name = Path::new(&path)
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or(&path);
            canonical.execute(params![asset_id, file_name, path])?;
        }
    }
    transaction.execute(
        "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
         SELECT lower(substr(hex(a.id), 1, 8) || '-' || substr(hex(a.id), 9, 4) || '-' ||
                      substr(hex(a.id), 13, 4) || '-' || substr(hex(a.id), 17, 4) || '-' ||
                      substr(hex(a.id), 21)),
                COALESCE(loc.file_name, backup.file_name), COALESCE(loc.path, backup.path),
                COALESCE(backup.tags, ''),
                COALESCE(
                  backup.metadata,
                  a.media_type || CASE
                    WHEN a.width IS NOT NULL AND a.height IS NOT NULL
                    THEN ' ' || a.width || 'x' || a.height
                    ELSE ''
                  END
                )
         FROM reconciliation_search_affected AS affected
         JOIN assets AS a ON a.id = affected.asset_id
         LEFT JOIN reconciliation_search_canonical AS loc ON loc.asset_id = a.id
         LEFT JOIN reconciliation_search_backup AS backup
           ON replace(backup.asset_id, '-', '') = lower(hex(a.id))
         WHERE loc.asset_id IS NOT NULL OR backup.asset_id IS NOT NULL",
        [],
    )?;
    transaction.execute_batch(
        "DELETE FROM reconciliation_search_affected;
         DELETE FROM reconciliation_search_backup;
         DELETE FROM reconciliation_search_canonical",
    )?;
    Ok(())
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

#[cfg(test)]
fn heartbeat_scan_at_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    renewed_at_ms: i64,
    lease_expires_at_ms: i64,
) -> Result<(), CatalogError> {
    let updated = transaction.execute(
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

pub fn reconcile_stale_locations_in_transaction(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    scan_id: Uuid,
    completed_at_ms: i64,
) -> Result<usize, CatalogError> {
    let affected_asset_ids = {
        let mut statement = transaction.prepare(
            "SELECT DISTINCT asset_id
             FROM asset_locations
             WHERE root_id = ?1 AND file_action_missing = 0
               AND NOT EXISTS (SELECT 1 FROM trash_operations pending
                 WHERE pending.state IN ('prepared', 'moved', 'trashed', 'restoring')
                   AND (pending.location_id = asset_locations.location_id OR
                     pending.original_path_key = atlas_query_absolute_path(
                       (SELECT path_key FROM roots WHERE id = asset_locations.root_id),
                       asset_locations.relative_path_key)))
               AND (last_seen_scan_id IS NULL OR last_seen_scan_id != ?2)",
        )?;
        statement
            .query_map(params![root_id, scan_id], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let removed_location_count = transaction.execute(
        "DELETE FROM asset_locations
         WHERE root_id = ?1 AND file_action_missing = 0
           AND NOT EXISTS (SELECT 1 FROM trash_operations pending
             WHERE pending.state IN ('prepared', 'moved', 'trashed', 'restoring')
               AND (pending.location_id = asset_locations.location_id OR
                 pending.original_path_key = atlas_query_absolute_path(
                   (SELECT path_key FROM roots WHERE id = asset_locations.root_id),
                   asset_locations.relative_path_key)))
           AND (last_seen_scan_id IS NULL OR last_seen_scan_id != ?2)",
        params![root_id, scan_id],
    )?;
    for asset_id in affected_asset_ids {
        transaction.execute(
            "UPDATE assets
             SET missing = CASE
               WHEN EXISTS (SELECT 1 FROM asset_locations locations WHERE locations.asset_id = assets.id AND locations.file_action_missing = 0)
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
         ) VALUES (?1, NULL, ?2, ?3, ?4, ?7, 0, 0, NULL, 0, 0, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
           media_type = excluded.media_type,
           width = excluded.width,
           height = excluded.height,
           captured_at = COALESCE(excluded.captured_at, assets.captured_at),
           missing = 0,
           updated_at = excluded.updated_at
         WHERE assets.media_type IS NOT excluded.media_type
            OR assets.width IS NOT excluded.width
            OR assets.height IS NOT excluded.height
            OR assets.captured_at IS NOT COALESCE(excluded.captured_at, assets.captured_at)
            OR assets.missing != 0",
        params![
            scanned.asset_id,
            scanned.media_type,
            i64::from(scanned.width),
            i64::from(scanned.height),
            started_at_ms,
            updated_at_ms,
            scanned.captured_at_ms,
        ],
    )?;
    transaction.execute(
        "INSERT INTO asset_locations (
           location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
           file_id, file_id_key, path_key_verified, byte_size, modified_at,
           modified_at_seconds, modified_at_nanoseconds, last_seen_at,
           asset_id_search, last_seen_scan_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(root_id, relative_path_key) WHERE relative_path_key IS NOT NULL DO UPDATE SET
           asset_id = excluded.asset_id,
           relative_path_key = excluded.relative_path_key,
           relative_path_display = excluded.relative_path_display,
           file_id = excluded.file_id,
           file_id_key = excluded.file_id_key,
           path_key_verified = excluded.path_key_verified,
           byte_size = excluded.byte_size,
           modified_at = excluded.modified_at,
           modified_at_seconds = excluded.modified_at_seconds,
           modified_at_nanoseconds = excluded.modified_at_nanoseconds,
           last_seen_at = excluded.last_seen_at,
           asset_id_search = excluded.asset_id_search,
           last_seen_scan_id = excluded.last_seen_scan_id, file_action_missing = 0",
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
            scanned.modified_at_seconds,
            i64::from(scanned.modified_at_nanoseconds),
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
