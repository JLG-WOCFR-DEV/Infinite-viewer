//! Private durable file-action evidence; no Tauri, filesystem executor or serialized path DTOs.
use super::{
    CatalogError, CatalogStore, NativeFileIdKey, NativePathKey, NativePathKind, NativeTimestamp,
    RenameFingerprint, params,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

pub const MAX_ACTIVE_TRASH_OPERATIONS: usize = 1024;
const COLUMNS: &str = "operation_id, asset_id, location_id, original_path_key, parent_file_id_key,
 trash_directory_key, trash_directory_file_id_key, source_file_id_key, byte_size,
 modified_at_seconds, modified_at_nanoseconds, receipt_path_key, restore_path_key, state, recovery_bookmark";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrashState {
    Prepared,
    Moved,
    Trashed,
    Restoring,
    Restored,
    Cancelled,
}
impl TrashState {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Moved => "moved",
            Self::Trashed => "trashed",
            Self::Restoring => "restoring",
            Self::Restored => "restored",
            Self::Cancelled => "cancelled",
        }
    }
    fn decode(code: &str) -> Result<Self, CatalogError> {
        match code {
            "prepared" => Ok(Self::Prepared),
            "moved" => Ok(Self::Moved),
            "trashed" => Ok(Self::Trashed),
            "restoring" => Ok(Self::Restoring),
            "restored" => Ok(Self::Restored),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(CatalogError::InvalidTrashOperation),
        }
    }
}

/// Paths and fingerprints are deliberately neither Debug nor serializable.
pub struct PreparedTrash {
    pub operation_id: Uuid,
    pub asset_id: Uuid,
    pub location_id: Uuid,
    pub original_path: NativePathKey,
    pub parent_file_id: NativeFileIdKey,
    pub trash_directory: NativePathKey,
    pub trash_directory_file_id: NativeFileIdKey,
    pub fingerprint: RenameFingerprint,
    /// Opaque host-owned recovery reference; bounded, private and never serialized.
    pub recovery_bookmark: Option<Vec<u8>>,
}

impl PreparedTrash {
    fn validate(&self) -> Result<(), CatalogError> {
        use atlas_native_file_id::NativeFileIdPlatform;
        use atlas_native_path_key::NativePathPlatform;
        let platform = match self.original_path.platform() {
            NativePathPlatform::Unix => NativeFileIdPlatform::Unix,
            NativePathPlatform::Windows => NativeFileIdPlatform::Windows,
        };
        if self.operation_id.is_nil()
            || self.asset_id.is_nil()
            || self.location_id.is_nil()
            || self.original_path.kind() != NativePathKind::Absolute
            || self.trash_directory.kind() != NativePathKind::Absolute
            || self.original_path.platform() != self.trash_directory.platform()
            || self.original_path == self.trash_directory
            || self.parent_file_id.platform() != platform
            || self.trash_directory_file_id.platform() != platform
            || self.fingerprint.file_id().platform() != platform
            || self
                .recovery_bookmark
                .as_ref()
                .is_some_and(|data| data.is_empty() || data.len() > 65_536)
        {
            return Err(CatalogError::InvalidTrashOperation);
        }
        Ok(())
    }
}
pub struct TrashOperation {
    pub evidence: PreparedTrash,
    pub receipt_path: Option<NativePathKey>,
    pub restore_path: Option<NativePathKey>,
    pub state: TrashState,
}

impl CatalogStore {
    /// Commits intent before an OS mutation. Rejects foreign, replaced or already retired locations.
    /// # Errors
    /// Invalid evidence, saturation or a database write leaves the source unchanged.
    pub fn prepare_trash(&mut self, evidence: &PreparedTrash, now: i64) -> Result<(), CatalogError> {
        evidence.validate()?;
        if now < 0 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_trash_location(&tx, evidence, true)?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM trash_operations WHERE state IN ('prepared', 'moved', 'trashed', 'restoring')", [], |row| row.get(0))?;
        if count >= 1024 {
            return Err(CatalogError::TrashOperationLimit);
        }
        tx.execute(
            "INSERT INTO trash_operations(operation_id, asset_id, location_id, original_path_key,
          parent_file_id_key, trash_directory_key, trash_directory_file_id_key, source_file_id_key,
          byte_size, modified_at_seconds, modified_at_nanoseconds, state, created_at_ms, updated_at_ms, recovery_bookmark)
          VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'prepared', ?12, ?12, ?13)",
            params![
                evidence.operation_id,
                evidence.asset_id,
                evidence.location_id,
                evidence.original_path.as_blob(),
                evidence.parent_file_id.as_blob(),
                evidence.trash_directory.as_blob(),
                evidence.trash_directory_file_id.as_blob(),
                evidence.fingerprint.file_id().as_blob(),
                i64::try_from(evidence.fingerprint.byte_size()).map_err(|_| {
                    CatalogError::IntegerOverflow {
                        field: "trash byte size",
                    }
                })?,
                evidence.fingerprint.modified_at().seconds(),
                evidence.fingerprint.modified_at().nanoseconds(),
                now,
                evidence.recovery_bookmark.as_deref(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Reads one private operation from the durable catalogue.
    /// # Errors
    /// Missing or malformed journal data is rejected.
    pub fn read_trash(&self, id: Uuid) -> Result<TrashOperation, CatalogError> {
        let sql = format!("SELECT {COLUMNS} FROM trash_operations WHERE operation_id = ?1");
        self.connection
            .query_row(&sql, [id], decode_row)
            .optional()?
            .ok_or(CatalogError::InvalidTrashOperation)
    }

    /// Reads the newest outstanding intent or undoable operation, preserving global LIFO order.
    /// # Errors
    /// Database or malformed evidence errors.
    pub fn last_trash(&self) -> Result<Option<TrashOperation>, CatalogError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM trash_operations WHERE state IN ('prepared', 'moved', 'trashed', 'restoring') ORDER BY sequence DESC LIMIT 1"
        );
        Ok(self.connection.query_row(&sql, [], decode_row).optional()?)
    }

    /// Bounded pending startup work; completed undo history is not rescanned.
    /// # Errors
    /// Database or malformed evidence errors.
    pub fn pending_trash(&self) -> Result<Vec<TrashOperation>, CatalogError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM trash_operations WHERE state IN ('prepared', 'moved', 'restoring') ORDER BY sequence LIMIT {MAX_ACTIVE_TRASH_OPERATIONS}"
        );
        let mut statement = self.connection.prepare(&sql)?;
        Ok(statement
            .query_map([], decode_row)?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Persists the exact OS receipt before changing availability.
    /// # Errors
    /// An invalid receipt or wrong phase leaves the intent recoverable.
    pub fn record_trash_receipt(
        &self,
        id: Uuid,
        receipt: &NativePathKey,
        now: i64,
    ) -> Result<(), CatalogError> {
        let item = self.read_trash(id)?;
        let path = receipt.to_path_buf()?;
        let directory = item.evidence.trash_directory.to_path_buf()?;
        if receipt.kind() != NativePathKind::Absolute
            || path.parent() != Some(directory.as_path())
            || receipt == &item.evidence.original_path
        {
            return Err(CatalogError::InvalidTrashOperation);
        }
        if item.state == TrashState::Moved && item.receipt_path.as_ref() == Some(receipt) {
            return Ok(());
        }
        self.transition_trash(id, "prepared", "moved", Some(receipt), None, now)
    }

    /// Atomically closes the move and updates all aliases of this selected physical location.
    /// # Errors
    /// Failed catalogue reconciliation leaves phase Moved and its exact receipt intact.
    pub fn commit_trash(&mut self, id: Uuid, now: i64) -> Result<(), CatalogError> {
        self.commit_trash_availability(id, TrashState::Moved, "moved", "trashed", true, now)
    }

    /// Persists the verified current restore target before the OS restore call.
    /// # Errors
    /// Wrong phase or malformed paths are rejected.
    pub fn begin_trash_restore(
        &mut self,
        id: Uuid,
        target: &NativePathKey,
        now: i64,
    ) -> Result<(), CatalogError> {
        if target.kind() != NativePathKind::Absolute {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let item = self.read_trash(id)?;
        if item.state == TrashState::Restoring && item.restore_path.as_ref() == Some(target) {
            return Ok(());
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = ensure_trash_location(&tx, &item.evidence, false)?;
        if current != *target {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let changed = tx.execute("UPDATE trash_operations SET state = 'restoring', restore_path_key = ?2, failure_code = NULL, updated_at_ms = ?3 WHERE operation_id = ?1 AND state = 'trashed'", params![id, target.as_blob(), now])?;
        if changed != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        tx.commit()?;
        Ok(())
    }

    /// Restores availability and closes Undo in the same transaction.
    /// # Errors
    /// A catalogue failure retains phase Restoring for idempotent recovery.
    pub fn commit_trash_restore(&mut self, id: Uuid, now: i64) -> Result<(), CatalogError> {
        self.commit_trash_availability(id, TrashState::Restoring, "restoring", "restored", false, now)
    }

    /// Cancels an unexecuted intent after the host verifies the original still matches.
    /// # Errors
    /// Wrong phase or database errors.
    pub fn cancel_trash(&mut self, id: Uuid, now: i64) -> Result<(), CatalogError> {
        let tx = self.connection.transaction()?;
        let count = tx.execute("UPDATE trash_operations SET state = 'cancelled', failure_code = NULL, updated_at_ms = ?2 WHERE operation_id = ?1 AND state = 'prepared'", params![id, now])?;
        if count != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        super::trash_history::prune_terminal(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn transition_trash(
        &self,
        id: Uuid,
        from: &str,
        to: &str,
        receipt: Option<&NativePathKey>,
        target: Option<&NativePathKey>,
        now: i64,
    ) -> Result<(), CatalogError> {
        let count = self.connection.execute("UPDATE trash_operations SET state = ?3, receipt_path_key = COALESCE(?4, receipt_path_key), restore_path_key = COALESCE(?5, restore_path_key), failure_code = NULL, updated_at_ms = ?6 WHERE operation_id = ?1 AND state = ?2", params![id, from, to, receipt.map(NativePathKey::as_blob), target.map(NativePathKey::as_blob), now])?;
        if count != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        Ok(())
    }

    fn commit_trash_availability(
        &mut self,
        id: Uuid,
        expected: TrashState,
        from: &str,
        to: &str,
        missing: bool,
        now: i64,
    ) -> Result<(), CatalogError> {
        let item = self.read_trash(id)?;
        if item.state != expected {
            return Err(CatalogError::InvalidTrashOperation);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current_path = ensure_trash_location(&tx, &item.evidence, false)?;
        if !missing && item.restore_path.as_ref() != Some(&current_path) {
            return Err(CatalogError::InvalidTrashOperation);
        }
        super::location_availability::set_missing_in_transaction(
            &tx,
            item.evidence.asset_id,
            item.evidence.location_id,
            missing,
            now,
        )?;
        let count = tx.execute("UPDATE trash_operations SET state = ?3, failure_code = NULL, updated_at_ms = ?4 WHERE operation_id = ?1 AND state = ?2", params![id, from, to, now])?;
        if count != 1 {
            return Err(CatalogError::InvalidTrashOperation);
        }
        super::trash_history::prune_terminal(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

fn ensure_trash_location(
    tx: &Transaction<'_>,
    evidence: &PreparedTrash,
    preparing: bool,
) -> Result<NativePathKey, CatalogError> {
    let (absolute, id, size, seconds, nanos, missing): (Vec<u8>, Option<Vec<u8>>, i64, Option<i64>, Option<u32>, bool) = tx.query_row(
        "SELECT atlas_query_absolute_path(roots.path_key, locations.relative_path_key), locations.file_id_key,
          locations.byte_size, locations.modified_at_seconds, locations.modified_at_nanoseconds, locations.file_action_missing
          FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
          WHERE locations.location_id = ?1 AND locations.asset_id = ?2 AND locations.path_key_verified = 1 AND roots.path_key_verified = 1",
        params![evidence.location_id, evidence.asset_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)))?;
    let path = NativePathKey::from_blob(absolute)?;
    if id.as_deref() != Some(evidence.fingerprint.file_id().as_blob())
        || u64::try_from(size).ok() != Some(evidence.fingerprint.byte_size())
        || seconds != Some(evidence.fingerprint.modified_at().seconds())
        || nanos != Some(evidence.fingerprint.modified_at().nanoseconds())
        || (preparing && (missing || path != evidence.original_path))
    {
        return Err(CatalogError::InvalidTrashOperation);
    }
    Ok(path)
}

fn decode_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrashOperation> {
    let invalid = || rusqlite::Error::InvalidQuery;
    let path = |index| NativePathKey::from_blob(row.get::<_, Vec<u8>>(index)?).map_err(|_| invalid());
    let file_id =
        |index| NativeFileIdKey::try_from_blob(&row.get::<_, Vec<u8>>(index)?).map_err(|_| invalid());
    let optional_path = |index| {
        row.get::<_, Option<Vec<u8>>>(index)?
            .map(NativePathKey::from_blob)
            .transpose()
            .map_err(|_| invalid())
    };
    let size = u64::try_from(row.get::<_, i64>(8)?).map_err(|_| invalid())?;
    let timestamp = NativeTimestamp::new(row.get(9)?, row.get(10)?).ok_or_else(invalid)?;
    let item = TrashOperation {
        evidence: PreparedTrash {
            operation_id: row.get(0)?,
            asset_id: row.get(1)?,
            location_id: row.get(2)?,
            original_path: path(3)?,
            parent_file_id: file_id(4)?,
            trash_directory: path(5)?,
            trash_directory_file_id: file_id(6)?,
            fingerprint: RenameFingerprint::new(file_id(7)?, size, timestamp),
            recovery_bookmark: row.get(14)?,
        },
        receipt_path: optional_path(11)?,
        restore_path: optional_path(12)?,
        state: TrashState::decode(&row.get::<_, String>(13)?).map_err(|_| invalid())?,
    };
    item.evidence.validate().map_err(|_| invalid())?;
    for key in item.receipt_path.iter().chain(item.restore_path.iter()) {
        if key.kind() != NativePathKind::Absolute || key.platform() != item.evidence.original_path.platform()
        {
            return Err(invalid());
        }
    }
    if let Some(receipt) = &item.receipt_path
        && (receipt == &item.evidence.original_path
            || receipt.parent().map_err(|_| invalid())?.as_ref() != Some(&item.evidence.trash_directory))
    {
        return Err(invalid());
    }
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::super::CatalogStoreConfig;
    use super::*;
    use atlas_native_file_id::{NativeFileIdParts, NativeFileIdPlatform, NativeFileIdProbe, probe_path};
    use std::path::Path;
    fn identity(path: &Path) -> Result<NativeFileIdKey, Box<dyn std::error::Error>> {
        match probe_path(path)? {
            NativeFileIdProbe::Supported(key) => Ok(key),
            NativeFileIdProbe::Unsupported(_) => Err("native identity required by fixture".into()),
        }
    }
    fn fixture(
        store: &mut CatalogStore,
        directory: &Path,
    ) -> Result<PreparedTrash, Box<dyn std::error::Error>> {
        let folder = directory.join("source");
        let trash = directory.join("owned-trash");
        std::fs::create_dir_all(&folder)?;
        std::fs::create_dir_all(&trash)?;
        image::RgbaImage::new(2, 2).save(folder.join("image.png"))?;
        let report =
            atlas_library_scanner::scan_root(&folder, atlas_library_scanner::ScanOptions::default())?;
        let summary = store.apply_scan_report(&report)?;
        let row = &crate::tests::legacy_v16_browse_fixture(store, summary.root_id)?.assets[0];
        Ok(PreparedTrash {
            operation_id: Uuid::new_v4(),
            asset_id: row.asset_id,
            location_id: row.location_key,
            original_path: NativePathKey::from_absolute_path(
                &store
                    .resolve_native_location(row.asset_id, row.location_key)?
                    .path,
            )?,
            parent_file_id: identity(&folder)?,
            trash_directory: NativePathKey::from_absolute_path(&trash)?,
            trash_directory_file_id: identity(&trash)?,
            fingerprint: RenameFingerprint::new(
                report.assets[0].file_id_key.clone().ok_or("missing file ID")?,
                report.assets[0].byte_size,
                NativeTimestamp::new(
                    report.assets[0].modified_at_seconds,
                    report.assets[0].modified_at_nanoseconds,
                )
                .ok_or("invalid timestamp")?,
            ),
            recovery_bookmark: None,
        })
    }
    #[test]
    fn intent_receipt_and_undo_survive_reopen_and_preserve_location() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
        let mut store = CatalogStore::open(&config)?;
        let evidence = fixture(&mut store, directory.path())?;
        store.prepare_trash(&evidence, 1)?;
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert_eq!(
            store.last_trash()?.ok_or("missing intent")?.state,
            TrashState::Prepared
        );
        let receipt = NativePathKey::from_absolute_path(&directory.path().join("owned-trash/image.png"))?;
        std::fs::rename(evidence.original_path.to_path_buf()?, receipt.to_path_buf()?)?;
        store.record_trash_receipt(evidence.operation_id, &receipt, 2)?;
        store.commit_trash(evidence.operation_id, 3)?;
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert_eq!(
            store.last_trash()?.ok_or("missing history")?.state,
            TrashState::Trashed
        );
        store.begin_trash_restore(evidence.operation_id, &evidence.original_path, 4)?;
        std::fs::rename(receipt.to_path_buf()?, evidence.original_path.to_path_buf()?)?;
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert_eq!(store.pending_trash()?[0].state, TrashState::Restoring);
        store.commit_trash_restore(evidence.operation_id, 5)?;
        assert!(store.last_trash()?.is_none());
        assert_eq!(
            store
                .resolve_native_location(evidence.asset_id, evidence.location_id)?
                .path,
            evidence.original_path.to_path_buf()?
        );
        store.quick_check()?;
        Ok(())
    }
    #[test]
    fn catalogue_failure_rolls_back_availability_and_keeps_receipt() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let evidence = fixture(&mut store, directory.path())?;
        store.prepare_trash(&evidence, 1)?;
        let receipt = NativePathKey::from_absolute_path(&directory.path().join("owned-trash/image.png"))?;
        store.record_trash_receipt(evidence.operation_id, &receipt, 2)?;
        store.connection.execute_batch("CREATE TRIGGER fail_trash_commit BEFORE UPDATE OF state ON trash_operations WHEN NEW.state = 'trashed' BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;")?;
        assert!(store.commit_trash(evidence.operation_id, 3).is_err());
        assert_eq!(store.read_trash(evidence.operation_id)?.state, TrashState::Moved);
        let missing: bool = store.connection.query_row(
            "SELECT file_action_missing FROM asset_locations WHERE location_id = ?1",
            [evidence.location_id],
            |row| row.get(0),
        )?;
        assert!(!missing);
        store.connection.execute_batch("DROP TRIGGER fail_trash_commit")?;
        store.commit_trash(evidence.operation_id, 4)?;
        Ok(())
    }
    #[test]
    fn wrong_capability_foreign_receipt_and_illegal_transition_are_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let mut evidence = fixture(&mut store, directory.path())?;
        let asset = evidence.asset_id;
        evidence.asset_id = Uuid::new_v4();
        assert!(store.prepare_trash(&evidence, 1).is_err());
        evidence.asset_id = asset;
        evidence.recovery_bookmark = Some(Vec::new());
        assert!(store.prepare_trash(&evidence, 1).is_err());
        evidence.recovery_bookmark = Some(vec![0; 65_537]);
        assert!(store.prepare_trash(&evidence, 1).is_err());
        evidence.recovery_bookmark = None;
        store.prepare_trash(&evidence, 1)?;
        assert!(store.prepare_trash(&evidence, 1).is_err());
        assert!(
            store
                .record_trash_receipt(evidence.operation_id, &evidence.original_path, 2)
                .is_err()
        );
        assert!(store.commit_trash_restore(evidence.operation_id, 2).is_err());
        assert!(
            store
                .connection
                .execute(
                    "UPDATE trash_operations SET state = 'restored' WHERE operation_id = ?1",
                    [evidence.operation_id]
                )
                .is_err()
        );
        assert!(
            store
                .connection
                .execute(
                    "UPDATE trash_operations SET byte_size = 2 WHERE operation_id = ?1",
                    [evidence.operation_id]
                )
                .is_err()
        );
        assert_eq!(store.pending_trash()?.len(), 1);
        Ok(())
    }

    #[test]
    fn incomplete_trash_intent_preserves_location_through_missing_scan_reconciliation()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let evidence = fixture(&mut store, directory.path())?;
        let root = store
            .resolve_native_location(evidence.asset_id, evidence.location_id)?
            .root_id;
        let overlap = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let overlap_root = store.apply_scan_report(&overlap)?.root_id;
        store.prepare_trash(&evidence, 1)?;
        std::fs::rename(
            evidence.original_path.to_path_buf()?,
            directory.path().join("owned-trash/image.png"),
        )?;
        let tx = store.connection.transaction()?;
        assert_eq!(
            super::super::scan::reconcile_stale_locations_in_transaction(&tx, root, Uuid::new_v4(), 2)?,
            0,
            "a pending durable file action must retain its location capability"
        );
        assert_eq!(
            super::super::scan::reconcile_stale_locations_in_transaction(
                &tx,
                overlap_root,
                Uuid::new_v4(),
                2
            )?,
            0,
            "an overlapping exact-path alias must retain its location capability"
        );
        tx.commit()?;
        assert!(
            store
                .resolve_native_location(evidence.asset_id, evidence.location_id)
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn malformed_persisted_paths_and_nil_owners_are_rejected_before_recovery()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let evidence = fixture(&mut store, directory.path())?;
        store.prepare_trash(&evidence, 1)?;
        // Model corruption imported from outside the typed API, bypassing only the fixture's guard.
        store
            .connection
            .execute_batch("DROP TRIGGER trash_operations_evidence_immutable; DROP TRIGGER trash_operations_receipt_immutable;")?;
        let relative = NativePathKey::from_relative_path(Path::new("untrusted.png"))?;
        store.connection.execute(
            "UPDATE trash_operations SET original_path_key = ?1",
            [relative.as_blob()],
        )?;
        assert!(
            store.read_trash(evidence.operation_id).is_err(),
            "relative persisted evidence must never reach filesystem recovery"
        );
        store.connection.execute(
            "UPDATE trash_operations SET original_path_key = ?1, asset_id = ?2",
            params![evidence.original_path.as_blob(), Uuid::nil()],
        )?;
        assert!(
            store.pending_trash().is_err(),
            "nil owner must be rejected when decoding the journal"
        );
        store.connection.execute(
            "UPDATE trash_operations SET asset_id = ?1, receipt_path_key = ?2",
            params![evidence.asset_id, relative.as_blob()],
        )?;
        assert!(
            store.last_trash().is_err(),
            "relative receipt must never reach Undo"
        );
        let foreign = NativeFileIdKey::from_parts(match evidence.fingerprint.file_id().platform() {
            NativeFileIdPlatform::Unix => NativeFileIdParts::Windows {
                volume_serial: 1,
                file_id: [1; 16],
            },
            NativeFileIdPlatform::Windows => NativeFileIdParts::Unix { device: 1, inode: 1 },
        })?;
        store.connection.execute(
            "UPDATE trash_operations SET receipt_path_key = NULL, source_file_id_key = ?1",
            [foreign.as_blob()],
        )?;
        assert!(
            store.read_trash(evidence.operation_id).is_err(),
            "identity and path platforms must agree"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn migration_21_rolls_back_and_preserves_existing_catalogue_and_rename_history()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
        let mut store = crate::schema::open_fixture_at(&config, 21)?;
        let evidence = fixture(&mut store, directory.path())?;
        let root = store
            .resolve_native_location(evidence.asset_id, evidence.location_id)?
            .root_id;
        store.update_asset_classification(evidence.asset_id, 5, true, Some("yellow"), 10)?;
        store.set_asset_note(evidence.asset_id, "Migration 21 owned note")?;
        let board = Uuid::new_v4();
        store.connection.execute("INSERT INTO boards(id, name, created_at, updated_at, root_id, is_default) VALUES (?1, 'Canvas', 11, 11, ?2, 1)", params![board, root])?;
        store.connection.execute("INSERT INTO board_nodes(id, board_id, asset_id, location_id, node_kind, x, y, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, 'asset', 12, 24, 320, 180, 11)", params![Uuid::new_v4(), board, evidence.asset_id, evidence.location_id])?;
        let operation = crate::tests::prepared_operation_for_single_location(
            &store,
            directory.path(),
            Uuid::new_v4(),
            100,
        )?;
        store.prepare_rename_operation(&operation)?;
        let before_history = store.load_unresolved_rename_operations()?;
        let before_page = crate::tests::legacy_v16_browse_fixture(&store, root)?;
        store.connection.execute_batch(
            "DROP TABLE trash_operations; DELETE FROM schema_migrations WHERE version = 21;",
        )?;
        let faulty = format!(
            "{}\nSELECT missing_column FROM roots;",
            include_str!("../migrations/0021_trash_journal.sql")
        );
        assert!(crate::schema::apply_migration(&mut store.connection, 21, &faulty).is_err());
        assert_eq!(store.schema_version()?, 20);
        let tables: i64 = store.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'trash_operations'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(tables, 0);
        assert!(before_history == store.load_unresolved_rename_operations()?);
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        assert_eq!(store.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
        assert!(before_history == store.load_unresolved_rename_operations()?);
        assert_eq!(
            serde_json::to_value(before_page)?,
            serde_json::to_value(store.list_browse_assets(root, 0, 10)?)?
        );
        assert!(store.last_trash()?.is_none());
        assert_eq!(
            store.asset_note(evidence.asset_id)?.as_deref(),
            Some("Migration 21 owned note")
        );
        store.quick_check()?;
        Ok(())
    }
    #[test]
    fn history_is_redacted_paged_and_forgetting_keeps_missing_references()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let first = fixture(&mut store, directory.path())?;
        store.prepare_trash(&first, 1)?;
        assert!(store.forget_trash_history(first.operation_id).is_err());
        store.cancel_trash(first.operation_id, 2)?;
        let second = fixture(&mut store, directory.path())?;
        store.prepare_trash(&second, 3)?;
        let receipt = NativePathKey::from_absolute_path(&directory.path().join("owned-trash/image.png"))?;
        std::fs::rename(second.original_path.to_path_buf()?, receipt.to_path_buf()?)?;
        store.record_trash_receipt(second.operation_id, &receipt, 4)?;
        store.commit_trash(second.operation_id, 5)?;
        store.set_trash_failure(second.operation_id, "source-unavailable", 6)?;
        let page = store.trash_history(None, 1)?;
        assert_eq!((page.total, page.pending, page.active), (2, 0, 1));
        assert_eq!(page.entries[0].file_name, "image.png");
        assert_eq!(
            page.entries[0].failure_code.as_deref(),
            Some("source-unavailable")
        );
        let next = store.trash_history(page.next_cursor, 1)?;
        assert_eq!(next.entries[0].operation_id, first.operation_id);
        assert!(next.next_cursor.is_none());
        let root = store
            .resolve_native_location(second.asset_id, second.location_id)?
            .root_id;
        store.forget_trash_history(second.operation_id)?;
        assert!(receipt.to_path_buf()?.exists());
        let tx = store.connection.transaction()?;
        assert_eq!(
            super::super::scan::reconcile_stale_locations_in_transaction(&tx, root, Uuid::new_v4(), 7)?,
            0
        );
        tx.commit()?;
        assert!(
            store
                .resolve_native_location(second.asset_id, second.location_id)
                .is_ok()
        );
        assert!(store.trash_history(None, 0).is_err());
        assert!(store.trash_history(Some(Uuid::new_v4()), 20).is_err());
        assert!(
            store
                .set_trash_failure(first.operation_id, "source-unavailable", 8)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn terminal_history_is_bounded_without_evicting_recoverable_operations()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let mut evidence = fixture(&mut store, directory.path())?;
        for time in 1..=258 {
            evidence.operation_id = Uuid::new_v4();
            store.prepare_trash(&evidence, time)?;
            store.cancel_trash(evidence.operation_id, time)?;
        }
        assert_eq!(
            store.trash_history(None, 20)?.total,
            super::super::MAX_TERMINAL_TRASH_HISTORY
        );
        evidence.operation_id = Uuid::new_v4();
        store.prepare_trash(&evidence, 259)?;
        assert_eq!(store.trash_history(None, 20)?.pending, 1);
        assert_eq!(store.trash_history(None, 20)?.total, 257);
        assert!(store.read_trash(evidence.operation_id).is_ok());
        Ok(())
    }
}
