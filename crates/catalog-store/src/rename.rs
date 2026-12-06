//! The rename journal: prepared operations, entry checkpoints and catalogue commits.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use atlas_native_file_id::{NativeFileIdKey, NativeFileIdPlatform};
use atlas_native_path_key::{NativePathKey, NativePathKind, NativePathPlatform};
use atlas_rename_core::{
    PreparedRenameEntry, PreparedRenameOperation, RenameEntryState, RenameFingerprint, RenameJournalError,
    RenameOperationLineage, RenameOperationState, TransitionKind,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::{
    CatalogError, CatalogStore, browse::MAX_BROWSE_LOCATION_KEYS, rename_aliases, rename_query_history,
    rename_scope, storage::sqlite_integer, storage::sqlite_usize, storage::strict_hash,
    storage::strict_native_timestamp, storage::strict_u64, storage::strict_usize,
    storage::timestamp_to_milliseconds,
};

pub const MAX_USER_RENAME_OPERATION_PAGE_SIZE: usize = 100;

/// One strictly decoded entry from a rename journal operation.
///
/// The type is intentionally not serializable or printable because its native path keys are local
/// capabilities.
#[derive(Clone, Eq, PartialEq)]
pub struct RenameJournalEntryRecord {
    pub entry_index: usize,
    pub publish_order: usize,
    pub asset_id: Uuid,
    pub location_id: Uuid,
    pub root_id: Uuid,
    pub root_path_key: Option<NativePathKey>,
    pub root_directory_file_id_key: Option<NativeFileIdKey>,
    pub source_path: NativePathKey,
    pub target_path: NativePathKey,
    pub staging_path: NativePathKey,
    pub source_fingerprint: RenameFingerprint,
    pub transition_kind: TransitionKind,
    pub depends_on_location_id: Option<Uuid>,
    pub cycle_ordinal: Option<usize>,
    pub state: RenameEntryState,
    pub post_fingerprint: Option<RenameFingerprint>,
    pub failure_code: Option<String>,
    pub updated_at_ms: i64,
}

/// One strictly decoded rename operation and all of its recovery evidence.
///
/// The type is intentionally not serializable or printable because entries contain local native
/// path capabilities.
#[derive(Clone, Eq, PartialEq)]
pub struct RenameJournalOperationRecord {
    pub operation_id: Uuid,
    pub root_id: Uuid,
    pub owner: atlas_rename_core::RenameOwner,
    pub lineage: RenameOperationLineage,
    pub plan_hash: [u8; 32],
    pub analysis_hash: [u8; 32],
    pub state: RenameOperationState,
    pub revision: u64,
    pub failure_code: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub entries: Vec<RenameJournalEntryRecord>,
}

/// Redacted terminal evidence for one fully completed rename operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompletedRenameOperation {
    /// Persistent operation identifier.
    pub operation_id: Uuid,
    /// Final optimistic journal revision.
    pub revision: u64,
    /// Number of entries completed atomically with the operation.
    pub entry_count: usize,
}

/// Redacted terminal evidence for one rename operation.
///
/// Native paths and fingerprints intentionally remain private. This receipt is sufficient for an
/// idempotent retry to distinguish a completed publication from a cancellation or rollback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalRenameOperation {
    /// Persistent operation identifier.
    pub operation_id: Uuid,
    /// Final terminal state.
    pub state: RenameOperationState,
    /// Final optimistic journal revision.
    pub revision: u64,
    /// Number of entries closed by the terminal transition.
    pub entry_count: usize,
}

/// User-visible action that can be derived without exposing native journal evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserRenameOperationAction {
    /// Prepare an exact inverse of a completed forward operation.
    Undo,
    /// Resume an existing recoverable forward or rollback saga through the native runtime.
    Resume,
    /// Open the affected root for explicit human review.
    ReviewRoot,
    /// Review the frozen sources of one aggregate operation.
    ReviewSourceQuery,
    /// No safe user action is currently derivable.
    None,
}

/// Redacted rename operation status returned through an explicitly scoped query.
///
/// Native paths, fingerprints and durable failure codes are deliberately absent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserRenameOperation {
    /// Opaque durable operation identifier.
    pub operation_id: Uuid,
    /// Typed immutable operation provenance.
    pub lineage: RenameOperationLineage,
    /// Durable journal state.
    pub state: RenameOperationState,
    /// Number of journal entries in the operation.
    pub entry_count: usize,
    /// Current optimistic journal revision.
    pub revision: u64,
    /// Creation time in Unix milliseconds.
    pub created_at_ms: i64,
    /// Last durable update time in Unix milliseconds.
    pub updated_at_ms: i64,
    /// Strictly derived action that does not contain native evidence.
    pub action: UserRenameOperationAction,
}

/// Opaque stable-page boundary returned by [`CatalogStore::list_user_rename_operations`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserRenameOperationCursor {
    pub(crate) root_id: Uuid,
    pub(crate) created_at_ms: i64,
    pub(crate) operation_id: Uuid,
}

impl UserRenameOperationCursor {
    const TOKEN_PREFIX: &'static str = "ivr1_";
    const TOKEN_PAYLOAD_BYTES: usize = 40;
    const TOKEN_HEX_LENGTH: usize = Self::TOKEN_PAYLOAD_BYTES * 2;

    /// Encodes this boundary as a versioned opaque transport token.
    #[must_use]
    pub fn encode_token(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut payload = [0_u8; Self::TOKEN_PAYLOAD_BYTES];
        payload[..16].copy_from_slice(self.root_id.as_bytes());
        payload[16..24].copy_from_slice(&self.created_at_ms.to_be_bytes());
        payload[24..].copy_from_slice(self.operation_id.as_bytes());
        let mut token = String::with_capacity(Self::TOKEN_PREFIX.len() + Self::TOKEN_HEX_LENGTH);
        token.push_str(Self::TOKEN_PREFIX);
        for byte in payload {
            token.push(char::from(HEX[usize::from(byte >> 4)]));
            token.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        token
    }

    /// Decodes a transport token and proves that it was issued for the expected root.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidRenameOperationQuery`] for an unsupported version,
    /// malformed length or alphabet, nil identity, negative timestamp, or another root.
    pub fn decode_token(expected_root_id: Uuid, token: &str) -> Result<Self, CatalogError> {
        let encoded = token
            .strip_prefix(Self::TOKEN_PREFIX)
            .filter(|encoded| encoded.len() == Self::TOKEN_HEX_LENGTH && encoded.is_ascii())
            .ok_or(CatalogError::InvalidRenameOperationQuery)?;
        let mut payload = [0_u8; Self::TOKEN_PAYLOAD_BYTES];
        for (target, pair) in payload
            .iter_mut()
            .zip(encoded.as_bytes().as_chunks::<2>().0.iter())
        {
            let high = decode_cursor_hex_nibble(pair[0])?;
            let low = decode_cursor_hex_nibble(pair[1])?;
            *target = (high << 4) | low;
        }
        let root_id = Uuid::from_bytes(
            payload[..16]
                .try_into()
                .map_err(|_| CatalogError::InvalidRenameOperationQuery)?,
        );
        let created_at_ms = i64::from_be_bytes(
            payload[16..24]
                .try_into()
                .map_err(|_| CatalogError::InvalidRenameOperationQuery)?,
        );
        let operation_id = Uuid::from_bytes(
            payload[24..]
                .try_into()
                .map_err(|_| CatalogError::InvalidRenameOperationQuery)?,
        );
        if expected_root_id.is_nil()
            || root_id != expected_root_id
            || created_at_ms < 0
            || operation_id.is_nil()
        {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        Ok(Self {
            root_id,
            created_at_ms,
            operation_id,
        })
    }
}

/// One bounded page of root-scoped, redacted rename history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserRenameOperationsPage {
    /// Operations ordered by immutable creation time and operation ID, both descending.
    pub operations: Vec<UserRenameOperation>,
    /// Boundary for the next older page, when one exists.
    pub next_cursor: Option<UserRenameOperationCursor>,
}

pub const USER_RENAME_OPERATION_BASE_QUERY: &str = "SELECT operation.operation_id, operation.root_id,
            operation.operation_kind, operation.parent_operation_id,
            operation.state, operation.entry_count, operation.revision,
            operation.created_at_ms, operation.updated_at_ms,
            operation.failure_code,
            (SELECT COUNT(*) FROM rename_entries AS entries
             WHERE entries.operation_id = operation.operation_id),
            (SELECT COUNT(*) FROM rename_entries AS entries
             WHERE entries.operation_id = operation.operation_id
               AND (
                 NOT (
                   (operation.state = 'prepared' AND entries.state = 'planned')
                   OR (operation.state = 'staging'
                       AND entries.state IN ('planned', 'staged', 'needs_attention'))
                   OR (operation.state = 'publishing'
                       AND entries.state IN ('staged', 'published', 'needs_attention'))
                   OR (operation.state = 'catalog_pending'
                       AND entries.state IN ('published', 'catalogued', 'needs_attention'))
                   OR (operation.state = 'rolling_back'
                       AND entries.state IN (
                         'planned', 'staged', 'published', 'catalogued', 'rolling_back',
                         'rolled_back', 'cancelled', 'needs_attention'
                       ))
                   OR (operation.state = 'needs_attention' AND entries.state != 'completed')
                   OR (operation.state = 'completed' AND entries.state = 'completed')
                   OR (operation.state = 'rolled_back'
                       AND entries.state IN ('rolled_back', 'cancelled'))
                   OR (operation.state = 'cancelled' AND entries.state = 'cancelled')
                 )
                 OR entries.updated_at_ms < operation.created_at_ms
                 OR entries.updated_at_ms > operation.updated_at_ms
               )),
            (SELECT COUNT(*) FROM rename_entries AS entries
             WHERE entries.operation_id = operation.operation_id
               AND (
                 NOT (
                   (entries.post_file_id_key IS NULL
                    AND entries.post_byte_size IS NULL
                    AND entries.post_modified_at_seconds IS NULL
                    AND entries.post_modified_at_nanoseconds IS NULL)
                   OR
                   (entries.post_file_id_key IS NOT NULL
                    AND entries.post_byte_size IS NOT NULL
                    AND entries.post_modified_at_seconds IS NOT NULL
                    AND entries.post_modified_at_nanoseconds IS NOT NULL)
                 )
                 OR (entries.state IN ('published', 'catalogued', 'completed')
                     AND entries.post_file_id_key IS NULL)
               )),
            (SELECT COUNT(*) FROM rename_entries AS entries
             WHERE entries.operation_id = operation.operation_id
               AND (entries.state = 'needs_attention' OR entries.failure_code IS NOT NULL)),
            (SELECT COUNT(*) FROM rename_operations AS child
             WHERE child.operation_kind = 'undo'
               AND child.parent_operation_id = operation.operation_id
               AND child.state NOT IN ('cancelled', 'rolled_back')),
            parent.root_id, parent.state, parent.operation_kind,
            parent.parent_operation_id,
            operation.owner_kind, owner.query_id, owner.expected_revision,
            parent.owner_kind, parent_owner.query_id, parent_owner.expected_revision
     FROM rename_operations AS operation
     LEFT JOIN rename_query_owners AS owner ON owner.operation_id = operation.operation_id
     LEFT JOIN rename_operations AS parent
       ON parent.operation_id = operation.parent_operation_id
     LEFT JOIN rename_query_owners AS parent_owner ON parent_owner.operation_id = parent.operation_id";

impl CatalogStore {
    /// Atomically inserts an immutable rename plan and every recovery entry in the prepared state.
    ///
    /// After insertion, a set-based catalogue binding check proves that every selected
    /// `(root, asset, location, source path)` still names the durable location used to build the
    /// plan. Filesystem identity is revalidated again by the native executor immediately before
    /// mutation.
    ///
    /// # Errors
    ///
    /// Returns an error when the operation is invalid, another unresolved operation already owns
    /// the root, a selected location changed, or the transaction cannot commit. No partial journal
    /// survives an error.
    pub fn prepare_rename_operation(
        &mut self,
        operation: &PreparedRenameOperation,
    ) -> Result<(), CatalogError> {
        let entry_count = sqlite_usize(operation.entries().len(), "rename journal entry count")?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        validate_prepared_rename_lineage(&transaction, operation)?;
        transaction.execute(
            "INSERT INTO rename_operations (
               operation_id, root_id, operation_kind, parent_operation_id,
               plan_hash, analysis_hash, state, entry_count,
               revision, failure_code, created_at_ms, updated_at_ms, owner_kind
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, NULL, ?9, ?9, ?10)",
            params![
                operation.operation_id(),
                operation.root_id(),
                operation.lineage().storage_code(),
                operation.lineage().parent_operation_id(),
                operation.plan_hash().as_slice(),
                operation.analysis_hash().as_slice(),
                RenameOperationState::Prepared.storage_code(),
                entry_count,
                operation.created_at_ms(),
                match operation.owner() {
                    atlas_rename_core::RenameOwner::Root(_) => "root",
                    atlas_rename_core::RenameOwner::SourceQuery(_) => "source_query",
                },
            ],
        )?;
        rename_scope::prepare_owner(&transaction, operation)?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT INTO rename_entries (
                   operation_id, entry_index, publish_order, asset_id, location_id,
                   source_path_key, target_path_key, staging_path_key, source_file_id_key,
                   source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
                   transition_kind, depends_on_location_id, cycle_ordinal, state,
                   post_file_id_key, post_byte_size, post_modified_at_seconds,
                   post_modified_at_nanoseconds, failure_code, updated_at_ms
                 ) VALUES (
                   ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                   NULL, NULL, NULL, NULL, NULL, ?17
                 )",
            )?;
            for (entry_index, entry) in operation.entries().iter().enumerate() {
                insert.execute(params![
                    operation.operation_id(),
                    sqlite_usize(entry_index, "rename journal entry index")?,
                    sqlite_usize(entry.publish_order(), "rename journal publish order")?,
                    entry.asset_id(),
                    entry.location_id(),
                    entry.source_path().as_blob(),
                    entry.target_path().as_blob(),
                    entry.staging_path().as_blob(),
                    entry.source_fingerprint().file_id().as_blob(),
                    sqlite_integer(entry.source_fingerprint().byte_size(), "rename source byte size")?,
                    entry.source_fingerprint().modified_at().seconds(),
                    i64::from(entry.source_fingerprint().modified_at().nanoseconds()),
                    rename_transition_storage_code(entry.transition_kind()),
                    entry.depends_on_location_id(),
                    entry
                        .cycle_ordinal()
                        .map(|ordinal| sqlite_usize(ordinal, "rename cycle ordinal"))
                        .transpose()?,
                    RenameEntryState::Planned.storage_code(),
                    operation.created_at_ms(),
                ])?;
            }
        }
        validate_prepared_rename_catalogue_bindings(&transaction, operation)?;
        rename_scope::reserve_roots(&transaction, operation.operation_id())?;
        transaction.commit()?;
        Ok(())
    }

    /// Loads every non-terminal rename operation with all of its exact recovery evidence.
    ///
    /// Two bulk queries are used regardless of the number of operations. Every state code, hash,
    /// native path, native file identity, timestamp, count and cross-entry invariant is decoded
    /// strictly before any record is returned.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::MalformedRenameJournal`] when durable evidence is incomplete or
    /// contradictory, and a database error when the read fails.
    pub fn load_unresolved_rename_operations(
        &mut self,
    ) -> Result<Vec<RenameJournalOperationRecord>, CatalogError> {
        let transaction = self.connection.transaction()?;
        let mut operations = load_unresolved_rename_operation_headers(&transaction)?;
        load_unresolved_rename_entries(&transaction, &mut operations)?;
        validate_loaded_rename_operations(&operations)?;
        transaction.commit()?;
        Ok(operations.into_iter().map(|(_, operation)| operation).collect())
    }

    /// Loads the immutable confirmation hash for one rename operation without exposing paths.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::MalformedRenameJournal`] when the stored hash is malformed, or a
    /// database error when the lookup fails.
    pub fn rename_operation_plan_hash(&self, operation_id: Uuid) -> Result<Option<[u8; 32]>, CatalogError> {
        self.connection
            .query_row(
                "SELECT plan_hash FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(strict_hash)
            .transpose()
    }

    /// Loads the opaque catalogue location identifiers affected by one root-scoped rename.
    ///
    /// Native paths, names and fingerprints are deliberately not selected. The stored entry count,
    /// ordering and identifier uniqueness are validated before any identifiers are returned.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidRenameOperationQuery`] for nil identifiers and
    /// [`CatalogError::MalformedRenameJournal`] when durable entry evidence is contradictory.
    pub fn rename_operation_location_ids(
        &self,
        root_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, CatalogError> {
        if root_id.is_nil() || operation_id.is_nil() {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let mut statement = self.connection.prepare(
            "SELECT operation.entry_count, entry.location_id
             FROM rename_operations AS operation
             JOIN rename_entries AS entry USING(operation_id)
             WHERE operation.root_id = ?1 AND operation.operation_id = ?2 AND operation.owner_kind = 'root'
             ORDER BY entry.entry_index ASC",
        )?;
        let mut rows = statement.query(params![root_id, operation_id])?;
        let mut expected_entry_count = None;
        let mut location_ids = Vec::new();
        let mut unique_location_ids = HashSet::new();
        while let Some(row) = rows.next()? {
            let entry_count = strict_usize(row.get::<_, i64>(0)?)?;
            if entry_count == 0
                || entry_count > MAX_BROWSE_LOCATION_KEYS
                || expected_entry_count.is_some_and(|expected| expected != entry_count)
            {
                return Err(CatalogError::MalformedRenameJournal);
            }
            expected_entry_count = Some(entry_count);
            let location_id = row.get::<_, Uuid>(1)?;
            if location_id.is_nil() || !unique_location_ids.insert(location_id) {
                return Err(CatalogError::MalformedRenameJournal);
            }
            location_ids.push(location_id);
        }
        let Some(expected_entry_count) = expected_entry_count else {
            return Ok(None);
        };
        if location_ids.len() != expected_entry_count {
            return Err(CatalogError::MalformedRenameJournal);
        }
        Ok(Some(location_ids))
    }

    /// Lists one stable page of redacted rename history owned by a library root.
    ///
    /// The opaque cursor is bound to the requested root and uses immutable operation creation
    /// evidence, so concurrent journal checkpoints cannot move records between pages. Native
    /// paths, fingerprints and durable failure codes are never returned.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidRenameOperationQuery`] for a nil root, an out-of-range
    /// limit, or a cursor issued for another root. Malformed durable journal evidence fails the
    /// entire page closed.
    pub fn list_user_rename_operations(
        &self,
        root_id: Uuid,
        cursor: Option<UserRenameOperationCursor>,
        limit: usize,
    ) -> Result<UserRenameOperationsPage, CatalogError> {
        if root_id.is_nil()
            || !(1..=MAX_USER_RENAME_OPERATION_PAGE_SIZE).contains(&limit)
            || cursor.is_some_and(|cursor| {
                cursor.root_id != root_id || cursor.created_at_ms < 0 || cursor.operation_id.is_nil()
            })
        {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let cursor_created_at_ms = cursor.map(|cursor| cursor.created_at_ms);
        let cursor_operation_id = cursor.map(|cursor| cursor.operation_id);
        let query_limit = sqlite_usize(
            limit
                .checked_add(1)
                .ok_or(CatalogError::InvalidRenameOperationQuery)?,
            "rename operation page size",
        )?;
        let query = format!(
            "{USER_RENAME_OPERATION_BASE_QUERY}
             WHERE operation.root_id = ?1 AND operation.owner_kind = 'root'
             AND (
               ?2 IS NULL
               OR operation.created_at_ms < ?2
               OR (operation.created_at_ms = ?2 AND operation.operation_id < ?3)
             )
             ORDER BY operation.created_at_ms DESC, operation.operation_id DESC
             LIMIT ?4"
        );
        let mut statement = self.connection.prepare(&query)?;
        let mut rows = statement.query(params![
            root_id,
            cursor_created_at_ms,
            cursor_operation_id,
            query_limit
        ])?;
        let mut operations = Vec::with_capacity(limit.saturating_add(1));
        while let Some(row) = rows.next()? {
            operations.push(user_rename_operation_from_row(
                row,
                rename_query_history::HistoryScope::Root(root_id),
            )?);
        }
        let has_more = operations.len() > limit;
        operations.truncate(limit);
        let next_cursor = if has_more {
            operations.last().map(|operation| UserRenameOperationCursor {
                root_id,
                created_at_ms: operation.created_at_ms,
                operation_id: operation.operation_id,
            })
        } else {
            None
        };
        Ok(UserRenameOperationsPage {
            operations,
            next_cursor,
        })
    }

    /// Loads one redacted rename status when it belongs to the requested root.
    ///
    /// A missing operation and an operation owned by another root are intentionally
    /// indistinguishable. Native paths, fingerprints and durable failure codes are never
    /// returned.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidRenameOperationQuery`] for nil identifiers and
    /// [`CatalogError::MalformedRenameJournal`] when durable evidence is contradictory.
    pub fn rename_operation_status(
        &self,
        root_id: Uuid,
        operation_id: Uuid,
    ) -> Result<Option<UserRenameOperation>, CatalogError> {
        if root_id.is_nil() || operation_id.is_nil() {
            return Err(CatalogError::InvalidRenameOperationQuery);
        }
        let query = format!(
            "{USER_RENAME_OPERATION_BASE_QUERY}
             WHERE operation.root_id = ?1 AND operation.owner_kind = 'root'
             AND operation.operation_id = ?2"
        );
        let mut statement = self.connection.prepare(&query)?;
        let mut rows = statement.query(params![root_id, operation_id])?;
        let operation = rows
            .next()?
            .map(|row| user_rename_operation_from_row(row, rename_query_history::HistoryScope::Root(root_id)))
            .transpose()?;
        if rows.next()?.is_some() {
            return Err(CatalogError::MalformedRenameJournal);
        }
        Ok(operation)
    }

    /// Loads redacted terminal evidence for one completed rename operation.
    ///
    /// This makes recovery idempotent when the catalogue transaction committed but the caller did
    /// not receive its response. Native paths and file identities are intentionally not returned.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or terminal entry counts are contradictory.
    pub fn completed_rename_operation(
        &self,
        operation_id: Uuid,
    ) -> Result<Option<CompletedRenameOperation>, CatalogError> {
        let Some(terminal) = self.terminal_rename_operation(operation_id)? else {
            return Ok(None);
        };
        if terminal.state != RenameOperationState::Completed {
            return Ok(None);
        }
        Ok(Some(CompletedRenameOperation {
            operation_id,
            revision: terminal.revision,
            entry_count: terminal.entry_count,
        }))
    }

    /// Loads redacted evidence for a completed, cancelled, or rolled-back rename operation.
    ///
    /// Entry counts and terminal entry states are checked before a receipt is returned. This lets
    /// forward recovery and rollback retries remain idempotent without exposing native path
    /// capabilities.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::MalformedRenameJournal`] when the terminal operation and its entries
    /// disagree, and a database error when the read fails.
    pub fn terminal_rename_operation(
        &self,
        operation_id: Uuid,
    ) -> Result<Option<TerminalRenameOperation>, CatalogError> {
        let stored = self
            .connection
            .query_row(
                "SELECT operations.root_id, operations.operation_kind,
                        operations.parent_operation_id, operations.state,
                        operations.revision, operations.entry_count,
                        COUNT(entries.entry_index),
                        SUM(CASE WHEN entries.state = 'completed' THEN 1 ELSE 0 END),
                        SUM(CASE WHEN entries.state = 'rolled_back' THEN 1 ELSE 0 END),
                        SUM(CASE WHEN entries.state = 'cancelled' THEN 1 ELSE 0 END),
                        parent.root_id, parent.state, parent.operation_kind,
                        parent.parent_operation_id
                 FROM rename_operations AS operations
                 JOIN rename_entries AS entries USING(operation_id)
                 LEFT JOIN rename_operations AS parent
                   ON parent.operation_id = operations.parent_operation_id
                 WHERE operations.operation_id = ?1
                   AND operations.state IN ('completed', 'rolled_back', 'cancelled')
                 GROUP BY operations.operation_id, operations.root_id,
                          operations.operation_kind, operations.parent_operation_id,
                          operations.state, operations.revision, operations.entry_count,
                          parent.root_id, parent.state, parent.operation_kind,
                          parent.parent_operation_id",
                [operation_id],
                |row| {
                    Ok((
                        row.get::<_, Uuid>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<Uuid>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, Option<Uuid>>(10)?,
                        row.get::<_, Option<String>>(11)?,
                        row.get::<_, Option<String>>(12)?,
                        row.get::<_, Option<Uuid>>(13)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            root_id,
            operation_kind,
            parent_operation_id,
            state,
            revision,
            expected_count,
            actual_count,
            completed,
            rolled_back,
            cancelled,
            parent_root_id,
            parent_state,
            parent_kind,
            parent_parent_operation_id,
        )) = stored
        else {
            return Ok(None);
        };
        let lineage = strict_stored_rename_lineage(operation_id, &operation_kind, parent_operation_id)?;
        validate_stored_rename_lineage_parent(
            root_id,
            lineage,
            parent_root_id,
            parent_state.as_deref(),
            parent_kind.as_deref(),
            parent_parent_operation_id,
        )?;
        let state = RenameOperationState::from_storage_code(&state)
            .filter(|state| state.is_terminal())
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let valid_count = match state {
            RenameOperationState::Completed => completed,
            RenameOperationState::RolledBack => rolled_back
                .checked_add(cancelled)
                .ok_or(CatalogError::MalformedRenameJournal)?,
            RenameOperationState::Cancelled => cancelled,
            _ => return Err(CatalogError::MalformedRenameJournal),
        };
        if expected_count != actual_count || expected_count != valid_count {
            return Err(CatalogError::MalformedRenameJournal);
        }
        Ok(Some(TerminalRenameOperation {
            operation_id,
            state,
            revision: strict_u64(revision)?,
            entry_count: strict_usize(expected_count)?,
        }))
    }

    /// Loads the private, exact evidence required to create an inverse operation.
    ///
    /// Only a fully completed operation is returned. Every entry must be terminal, have one
    /// complete post-publication fingerprint, and still satisfy the immutable journal structure.
    /// Native paths and file identities remain inside Rust and are never serialized or printed.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::MalformedRenameJournal`] for incomplete or contradictory terminal
    /// evidence, and a database error when the read transaction fails.
    pub fn completed_rename_operation_evidence(
        &mut self,
        operation_id: Uuid,
    ) -> Result<Option<RenameJournalOperationRecord>, CatalogError> {
        let transaction = self.connection.transaction()?;
        let header = transaction
            .query_row(
                "SELECT operation.root_id, operation.operation_kind, operation.parent_operation_id,
                        operation.plan_hash, operation.analysis_hash, operation.entry_count,
                        operation.revision, operation.failure_code,
                        operation.created_at_ms, operation.updated_at_ms,
                        parent.root_id, parent.state, parent.operation_kind,
                        parent.parent_operation_id
                 FROM rename_operations AS operation
                 LEFT JOIN rename_operations AS parent
                   ON parent.operation_id = operation.parent_operation_id
                 WHERE operation.operation_id = ?1 AND operation.state = 'completed'",
                [operation_id],
                |row| {
                    Ok((
                        row.get::<_, Uuid>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<Uuid>>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                        row.get::<_, Vec<u8>>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, i64>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, Option<Uuid>>(10)?,
                        row.get::<_, Option<String>>(11)?,
                        row.get::<_, Option<String>>(12)?,
                        row.get::<_, Option<Uuid>>(13)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            root_id,
            operation_kind,
            parent_operation_id,
            plan_hash,
            analysis_hash,
            expected_count,
            revision,
            failure_code,
            created_at_ms,
            updated_at_ms,
            parent_root_id,
            parent_state,
            parent_kind,
            parent_parent_operation_id,
        )) = header
        else {
            transaction.commit()?;
            return Ok(None);
        };
        validate_stored_failure_code(failure_code.as_deref())?;
        if failure_code.is_some() || created_at_ms < 0 || updated_at_ms < created_at_ms {
            return Err(CatalogError::MalformedRenameJournal);
        }
        let expected_count = strict_usize(expected_count)?;
        let lineage = strict_stored_rename_lineage(operation_id, &operation_kind, parent_operation_id)?;
        validate_stored_rename_lineage_parent(
            root_id,
            lineage,
            parent_root_id,
            parent_state.as_deref(),
            parent_kind.as_deref(),
            parent_parent_operation_id,
        )?;
        let mut operation = RenameJournalOperationRecord {
            operation_id,
            root_id,
            owner: rename_scope::load_owner(&transaction, operation_id, root_id)?,
            lineage,
            plan_hash: strict_hash(plan_hash)?,
            analysis_hash: strict_hash(analysis_hash)?,
            state: RenameOperationState::Completed,
            revision: strict_u64(revision)?,
            failure_code,
            created_at_ms,
            updated_at_ms,
            entries: Vec::with_capacity(expected_count),
        };

        if let RenameOperationLineage::Undo { parent_operation_id } = lineage {
            let parent_owner = rename_scope::load_owner(&transaction, parent_operation_id, root_id)?;
            if !rename_scope::same_scope(operation.owner, parent_owner) {
                return Err(CatalogError::MalformedRenameJournal);
            }
        }

        load_completed_rename_entries(&transaction, &mut operation)?;
        validate_completed_rename_evidence(expected_count, &operation)?;
        transaction.commit()?;
        Ok(Some(operation))
    }

    /// Optimistically advances one operation state and revision in a single transaction.
    ///
    /// # Errors
    ///
    /// Returns a validation error for an illegal state edge, a checkpoint conflict when the
    /// expected revision/state no longer owns the operation, or a database error.
    #[allow(
        clippy::too_many_arguments,
        reason = "the checkpoint fence is intentionally explicit"
    )]
    pub fn transition_rename_operation(
        &mut self,
        operation_id: Uuid,
        expected_revision: u64,
        expected_state: RenameOperationState,
        next_state: RenameOperationState,
        updated_at_ms: i64,
        failure_code: Option<&str>,
    ) -> Result<u64, CatalogError> {
        if !expected_state.can_transition_to(next_state) {
            return Err(RenameJournalError::InvalidOperationTransition.into());
        }
        validate_failure_code(failure_code)?;
        if updated_at_ms < 0 {
            return Err(RenameJournalError::InvalidTimestamp.into());
        }
        let expected_revision = sqlite_integer(expected_revision, "rename operation revision")?;
        let next_revision = expected_revision
            .checked_add(1)
            .ok_or(CatalogError::IntegerOverflow {
                field: "rename operation revision",
            })?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "UPDATE rename_operations
             SET state = ?1, revision = ?2,
                 failure_code = COALESCE(?3, failure_code), updated_at_ms = ?4
             WHERE operation_id = ?5 AND revision = ?6 AND state = ?7 AND updated_at_ms <= ?4",
            params![
                next_state.storage_code(),
                next_revision,
                failure_code,
                updated_at_ms,
                operation_id,
                expected_revision,
                expected_state.storage_code(),
            ],
        )?;
        if changed != 1 {
            return Err(CatalogError::RenameCheckpointConflict { operation_id });
        }
        validate_rename_operation_phase_boundary(&transaction, operation_id, expected_state, next_state)?;
        finalize_terminal_rename_entries(
            &transaction,
            operation_id,
            expected_state,
            next_state,
            updated_at_ms,
        )?;
        transaction.commit()?;
        strict_u64(next_revision)
    }

    /// Atomically checkpoints one entry and bumps the owning operation revision.
    ///
    /// The operation state itself does not change. Supplying both expected states and the expected
    /// revision prevents a stale recovery worker from overwriting newer evidence.
    ///
    /// # Errors
    ///
    /// Returns a validation error for an illegal entry edge, a checkpoint conflict when ownership
    /// was lost, or a database error. Entry and operation changes always roll back together.
    #[allow(
        clippy::too_many_arguments,
        reason = "the checkpoint fence is intentionally explicit"
    )]
    pub fn checkpoint_rename_entry(
        &mut self,
        operation_id: Uuid,
        entry_index: usize,
        expected_revision: u64,
        expected_operation_state: RenameOperationState,
        expected_entry_state: RenameEntryState,
        next_entry_state: RenameEntryState,
        updated_at_ms: i64,
        post_fingerprint: Option<&RenameFingerprint>,
        failure_code: Option<&str>,
    ) -> Result<u64, CatalogError> {
        if !expected_entry_state.can_transition_to(next_entry_state) {
            return Err(RenameJournalError::InvalidEntryTransition.into());
        }
        if !rename_operation_allows_entry_checkpoint(
            expected_operation_state,
            expected_entry_state,
            next_entry_state,
        ) {
            return Err(RenameJournalError::InvalidEntryTransition.into());
        }
        if expected_entry_state != RenameEntryState::Published
            && next_entry_state == RenameEntryState::Published
            && post_fingerprint.is_none()
        {
            return Err(RenameJournalError::MissingPostFingerprint.into());
        }
        validate_failure_code(failure_code)?;
        if updated_at_ms < 0 {
            return Err(RenameJournalError::InvalidTimestamp.into());
        }
        let expected_revision = sqlite_integer(expected_revision, "rename operation revision")?;
        let next_revision = expected_revision
            .checked_add(1)
            .ok_or(CatalogError::IntegerOverflow {
                field: "rename operation revision",
            })?;
        let entry_index = sqlite_usize(entry_index, "rename journal entry index")?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let operation_changed = transaction.execute(
            "UPDATE rename_operations
             SET revision = ?1, updated_at_ms = ?2
             WHERE operation_id = ?3 AND revision = ?4 AND state = ?5 AND updated_at_ms <= ?2",
            params![
                next_revision,
                updated_at_ms,
                operation_id,
                expected_revision,
                expected_operation_state.storage_code(),
            ],
        )?;
        if operation_changed != 1 {
            return Err(CatalogError::RenameCheckpointConflict { operation_id });
        }
        if let Some(fingerprint) = post_fingerprint {
            let source_evidence = transaction
                .query_row(
                    "SELECT source_path_key, source_file_id_key, source_byte_size,
                            source_modified_at_seconds, source_modified_at_nanoseconds
                     FROM rename_entries
                     WHERE operation_id = ?1 AND entry_index = ?2 AND state = ?3",
                    params![operation_id, entry_index, expected_entry_state.storage_code()],
                    |row| {
                        Ok((
                            row.get::<_, Vec<u8>>(0)?,
                            row.get::<_, Vec<u8>>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    },
                )
                .optional()?
                .ok_or(CatalogError::RenameCheckpointConflict { operation_id })?;
            let source_platform = NativePathKey::from_blob(source_evidence.0)?.platform();
            let expected_file_platform = match source_platform {
                NativePathPlatform::Unix => NativeFileIdPlatform::Unix,
                NativePathPlatform::Windows => NativeFileIdPlatform::Windows,
            };
            if fingerprint.file_id().platform() != expected_file_platform {
                return Err(RenameJournalError::InconsistentIdentityPlatform.into());
            }
            let source_fingerprint = RenameFingerprint::new(
                NativeFileIdKey::try_from_blob(&source_evidence.1)?,
                strict_u64(source_evidence.2)?,
                strict_native_timestamp(source_evidence.3, source_evidence.4)?,
            );
            if *fingerprint != source_fingerprint {
                return Err(RenameJournalError::PostFingerprintChanged.into());
            }
        }
        let entry_changed = transaction.execute(
            "UPDATE rename_entries
             SET state = ?1,
                 post_file_id_key = COALESCE(?2, post_file_id_key),
                 post_byte_size = COALESCE(?3, post_byte_size),
                 post_modified_at_seconds = COALESCE(?4, post_modified_at_seconds),
                 post_modified_at_nanoseconds = COALESCE(?5, post_modified_at_nanoseconds),
                 failure_code = COALESCE(?6, failure_code),
                 updated_at_ms = ?7
             WHERE operation_id = ?8 AND entry_index = ?9 AND state = ?10 AND updated_at_ms <= ?7",
            params![
                next_entry_state.storage_code(),
                post_fingerprint.map(|fingerprint| fingerprint.file_id().as_blob()),
                post_fingerprint
                    .map(|fingerprint| sqlite_integer(fingerprint.byte_size(), "rename post byte size"))
                    .transpose()?,
                post_fingerprint.map(|fingerprint| fingerprint.modified_at().seconds()),
                post_fingerprint.map(|fingerprint| i64::from(fingerprint.modified_at().nanoseconds())),
                failure_code,
                updated_at_ms,
                operation_id,
                entry_index,
                expected_entry_state.storage_code(),
            ],
        )?;
        if entry_changed != 1 {
            return Err(CatalogError::RenameCheckpointConflict { operation_id });
        }
        transaction.commit()?;
        strict_u64(next_revision)
    }

    /// Atomically publishes a filesystem-complete rename into the catalogue and closes its journal.
    ///
    /// Every journal entry and its current catalogue location are revalidated before mutation. The
    /// selected native path keys are then released together so swaps and cycles cannot trip the
    /// uniqueness constraint, and every location is rewritten from its exact target key in one
    /// `IMMEDIATE` transaction. Asset identity, classifications, geometry, tags, metadata and cache
    /// rows are preserved; only location paths and their affected FTS documents change.
    ///
    /// # Errors
    ///
    /// Returns a checkpoint conflict when the caller lost the expected journal revision/state, a
    /// source/target error when catalogue evidence no longer matches, or a database error. Any
    /// error rolls back location, FTS and journal changes together.
    pub fn commit_published_rename(
        &mut self,
        operation_id: Uuid,
        expected_revision: u64,
        updated_at_ms: i64,
    ) -> Result<u64, CatalogError> {
        let fts5_enabled = self.fts5_enabled;
        commit_published_rename_with_hook(
            &mut self.connection,
            fts5_enabled,
            operation_id,
            expected_revision,
            updated_at_ms,
            &mut |_| Ok(()),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenameCatalogCommitBoundary {
    EvidenceStaged,
    NativeKeysReleased,
    LocationsUpdated,
    SearchRefreshed,
    EntriesCatalogued,
    OperationCompleted,
}

#[allow(
    clippy::too_many_arguments,
    reason = "the catalogue commit keeps every optimistic and fault-injection fence explicit"
)]
pub fn commit_published_rename_with_hook(
    connection: &mut Connection,
    fts5_enabled: bool,
    operation_id: Uuid,
    expected_revision: u64,
    updated_at_ms: i64,
    hook: &mut impl FnMut(RenameCatalogCommitBoundary) -> Result<(), CatalogError>,
) -> Result<u64, CatalogError> {
    if updated_at_ms < 0 {
        return Err(RenameJournalError::InvalidTimestamp.into());
    }
    let expected_revision = sqlite_integer(expected_revision, "rename operation revision")?;
    let next_revision = expected_revision
        .checked_add(1)
        .ok_or(CatalogError::IntegerOverflow {
            field: "rename operation revision",
        })?;
    let transaction = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    let operation =
        load_catalog_pending_rename(&transaction, operation_id, expected_revision, updated_at_ms)?;
    let staged_count = stage_rename_catalogue_evidence(&transaction, &operation)?
        + rename_aliases::stage_overlapping_aliases(&transaction, &operation)?;
    ensure_rename_targets_available(&transaction)?;
    hook(RenameCatalogCommitBoundary::EvidenceStaged)?;

    let released = transaction.execute(
        "UPDATE asset_locations
         SET relative_path_key = NULL, path_key_verified = 0
         WHERE location_id IN (SELECT location_id FROM pending_rename_catalogue)",
        [],
    )?;
    if released != staged_count {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    hook(RenameCatalogCommitBoundary::NativeKeysReleased)?;

    let updated = transaction.execute(
        "UPDATE asset_locations AS locations
         SET relative_path = pending.target_path_display,
             relative_path_key = pending.target_path_key,
             relative_path_display = pending.target_path_display,
             file_id_key = pending.post_file_id_key,
             path_key_verified = 1,
             byte_size = pending.post_byte_size,
             modified_at = pending.post_modified_at,
             modified_at_seconds = pending.post_modified_at_seconds,
             modified_at_nanoseconds = pending.post_modified_at_nanoseconds,
             asset_id_search = lower(
               substr(hex(pending.asset_id), 1, 8) || '-' || substr(hex(pending.asset_id), 9, 4) || '-' ||
               substr(hex(pending.asset_id), 13, 4) || '-' || substr(hex(pending.asset_id), 17, 4) || '-' ||
               substr(hex(pending.asset_id), 21)
             )
         FROM pending_rename_catalogue AS pending
         WHERE locations.location_id = pending.location_id",
        [],
    )?;
    if updated != staged_count {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    hook(RenameCatalogCommitBoundary::LocationsUpdated)?;

    if fts5_enabled {
        rename_aliases::refresh_staged_search_documents(&transaction)?;
    }
    hook(RenameCatalogCommitBoundary::SearchRefreshed)?;

    let catalogued = transaction.execute(
        "UPDATE rename_entries
         SET state = 'catalogued', updated_at_ms = ?1
         WHERE operation_id = ?2 AND state = 'published' AND updated_at_ms <= ?1",
        params![updated_at_ms, operation_id],
    )?;
    if catalogued != operation.entries.len() {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    hook(RenameCatalogCommitBoundary::EntriesCatalogued)?;

    let completed = transaction.execute(
        "UPDATE rename_operations
         SET state = 'completed', revision = ?1, updated_at_ms = ?2
         WHERE operation_id = ?3 AND revision = ?4 AND state = 'catalog_pending'
           AND updated_at_ms <= ?2",
        params![next_revision, updated_at_ms, operation_id, expected_revision],
    )?;
    if completed != 1 {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    hook(RenameCatalogCommitBoundary::OperationCompleted)?;

    let entries_completed = transaction.execute(
        "UPDATE rename_entries
         SET state = 'completed', updated_at_ms = ?1
         WHERE operation_id = ?2 AND state = 'catalogued' AND updated_at_ms <= ?1",
        params![updated_at_ms, operation_id],
    )?;
    if entries_completed != operation.entries.len() {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    transaction.execute("DELETE FROM pending_rename_catalogue", [])?;
    transaction.commit()?;
    strict_u64(next_revision)
}

fn load_catalog_pending_rename(
    transaction: &Transaction<'_>,
    operation_id: Uuid,
    expected_revision: i64,
    updated_at_ms: i64,
) -> Result<RenameJournalOperationRecord, CatalogError> {
    let mut operations = load_unresolved_rename_operation_headers(transaction)?;
    load_unresolved_rename_entries(transaction, &mut operations)?;
    validate_loaded_rename_operations(&operations)?;
    let operation = operations
        .into_iter()
        .find_map(|(_, operation)| (operation.operation_id == operation_id).then_some(operation))
        .ok_or(CatalogError::RenameCheckpointConflict { operation_id })?;
    let evidence_is_complete = operation.state == RenameOperationState::CatalogPending
        && sqlite_integer(operation.revision, "rename operation revision")? == expected_revision
        && operation.updated_at_ms <= updated_at_ms
        && operation
            .entries
            .iter()
            .all(|entry| entry.state == RenameEntryState::Published && entry.post_fingerprint.is_some());
    if !evidence_is_complete {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    Ok(operation)
}

fn stage_rename_catalogue_evidence(
    transaction: &Transaction<'_>,
    operation: &RenameJournalOperationRecord,
) -> Result<usize, CatalogError> {
    transaction.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_rename_catalogue (
           entry_index INTEGER NOT NULL,
           location_id BLOB PRIMARY KEY NOT NULL CHECK(length(location_id) = 16),
           asset_id BLOB NOT NULL CHECK(length(asset_id) = 16),
           root_id BLOB NOT NULL CHECK(length(root_id) = 16),
           target_path_key BLOB NOT NULL,
           target_path_display TEXT NOT NULL,
           post_file_id_key BLOB NOT NULL,
           post_byte_size INTEGER NOT NULL CHECK(post_byte_size >= 0),
           post_modified_at INTEGER NOT NULL,
           post_modified_at_seconds INTEGER NOT NULL,
           post_modified_at_nanoseconds INTEGER NOT NULL
             CHECK(post_modified_at_nanoseconds BETWEEN 0 AND 999999999),
           UNIQUE(root_id, target_path_key)
         ) STRICT;
         DELETE FROM pending_rename_catalogue;",
    )?;
    let mut bindings = transaction.prepare(
        "SELECT entries.entry_index, locations.location_id, locations.asset_id, locations.root_id,
                locations.relative_path_key, locations.file_id_key,
                locations.byte_size, locations.modified_at, roots.path_key, roots.directory_file_id_key
         FROM rename_entries AS entries
         JOIN asset_locations AS locations ON locations.location_id = entries.location_id
         JOIN roots ON roots.id = locations.root_id
         WHERE entries.operation_id = ?1
         ORDER BY entries.entry_index",
    )?;
    let mut rows = bindings.query([operation.operation_id])?;
    let mut stage = transaction.prepare_cached(
        "INSERT INTO pending_rename_catalogue (
           entry_index, location_id, asset_id, target_path_key, target_path_display,
           post_file_id_key, post_byte_size, post_modified_at,
           post_modified_at_seconds, post_modified_at_nanoseconds, root_id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    let mut staged_count = 0_usize;
    while let Some(row) = rows.next()? {
        let entry_index = strict_usize(row.get(0)?)?;
        let entry = operation
            .entries
            .get(entry_index)
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let current_root_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(8)?)?;
        let current_directory_id = row.get::<_, Option<Vec<u8>>>(9)?;
        if current_root_key.kind() != NativePathKind::Absolute
            || entry
                .root_path_key
                .as_ref()
                .is_some_and(|key| key != &current_root_key)
            || entry
                .root_directory_file_id_key
                .as_ref()
                .is_some_and(|key| current_directory_id.as_deref() != Some(key.as_blob()))
        {
            return Err(CatalogError::RenameSourceChanged {
                location_id: entry.location_id,
            });
        }
        let root_path = current_root_key.to_path_buf()?;
        validate_rename_catalogue_binding(row, entry.root_id, entry, &root_path)?;
        stage_rename_catalogue_target(&mut stage, entry_index, entry, &root_path, entry.root_id)?;
        staged_count += 1;
    }
    if staged_count != operation.entries.len() {
        return Err(CatalogError::RenameCheckpointConflict {
            operation_id: operation.operation_id,
        });
    }
    Ok(staged_count)
}

fn validate_rename_catalogue_binding(
    row: &rusqlite::Row<'_>,
    operation_root_id: Uuid,
    entry: &RenameJournalEntryRecord,
    root_path: &Path,
) -> Result<(), CatalogError> {
    let relative_path_key = row
        .get::<_, Option<Vec<u8>>>(4)?
        .map(NativePathKey::from_blob)
        .transpose()?;
    let file_id_key = row
        .get::<_, Option<Vec<u8>>>(5)?
        .map(|blob| NativeFileIdKey::try_from_blob(&blob))
        .transpose()?;
    let source_matches = relative_path_key
        .as_ref()
        .filter(|key| key.kind() == NativePathKind::Relative)
        .and_then(|key| key.to_path_buf().ok())
        .and_then(|relative| NativePathKey::from_absolute_path(&root_path.join(relative)).ok())
        .is_some_and(|source| source == entry.source_path);
    if row.get::<_, Uuid>(1)? != entry.location_id
        || row.get::<_, Uuid>(2)? != entry.asset_id
        || row.get::<_, Uuid>(3)? != operation_root_id
        || !source_matches
        || file_id_key.as_ref() != Some(entry.source_fingerprint.file_id())
        || strict_u64(row.get(6)?)? != entry.source_fingerprint.byte_size()
        || row.get::<_, i64>(7)? != timestamp_to_milliseconds(entry.source_fingerprint.modified_at())?
    {
        return Err(CatalogError::RenameSourceChanged {
            location_id: entry.location_id,
        });
    }
    Ok(())
}

pub fn stage_rename_catalogue_target(
    statement: &mut rusqlite::CachedStatement<'_>,
    entry_index: usize,
    entry: &RenameJournalEntryRecord,
    root_path: &Path,
    root_id: Uuid,
) -> Result<(), CatalogError> {
    let target_path = entry.target_path.to_path_buf()?;
    let target_relative =
        target_path
            .strip_prefix(root_path)
            .map_err(|_| CatalogError::RenameTargetOutsideRoot {
                location_id: entry.location_id,
            })?;
    let target_key = NativePathKey::from_relative_path(target_relative).map_err(|_| {
        CatalogError::RenameTargetOutsideRoot {
            location_id: entry.location_id,
        }
    })?;
    let post_fingerprint = entry
        .post_fingerprint
        .as_ref()
        .ok_or(CatalogError::MalformedRenameJournal)?;
    statement.execute(params![
        sqlite_usize(entry_index, "rename journal entry index")?,
        entry.location_id,
        entry.asset_id,
        target_key.as_blob(),
        target_key.display_lossy(),
        post_fingerprint.file_id().as_blob(),
        sqlite_integer(post_fingerprint.byte_size(), "rename post byte size")?,
        timestamp_to_milliseconds(post_fingerprint.modified_at())?,
        post_fingerprint.modified_at().seconds(),
        i64::from(post_fingerprint.modified_at().nanoseconds()),
        root_id,
    ])?;
    Ok(())
}

fn ensure_rename_targets_available(transaction: &Transaction<'_>) -> Result<(), CatalogError> {
    let conflict = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1
           FROM pending_rename_catalogue AS pending
           JOIN asset_locations AS locations
             ON locations.root_id = pending.root_id
            AND locations.relative_path_key = pending.target_path_key
           LEFT JOIN pending_rename_catalogue AS selected
             ON selected.location_id = locations.location_id
           WHERE selected.location_id IS NULL
         )",
        [],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if conflict {
        return Err(CatalogError::RenameTargetCatalogConflict);
    }
    Ok(())
}

fn load_unresolved_rename_operation_headers(
    connection: &Connection,
) -> Result<Vec<(usize, RenameJournalOperationRecord)>, CatalogError> {
    let mut statement = connection.prepare(
        "SELECT operation.operation_id, operation.root_id,
                operation.operation_kind, operation.parent_operation_id,
                operation.plan_hash, operation.analysis_hash, operation.state,
                operation.entry_count, operation.revision, operation.failure_code,
                operation.created_at_ms, operation.updated_at_ms,
                parent.root_id, parent.state, parent.operation_kind,
                parent.parent_operation_id,
                operation.owner_kind, owner.query_id, owner.expected_revision,
                parent.owner_kind, parent_owner.query_id, parent_owner.expected_revision
         FROM rename_operations AS operation
         LEFT JOIN rename_query_owners owner ON owner.operation_id = operation.operation_id
         LEFT JOIN rename_operations AS parent
           ON parent.operation_id = operation.parent_operation_id
         LEFT JOIN rename_query_owners parent_owner ON parent_owner.operation_id = parent.operation_id
         WHERE operation.state NOT IN ('completed', 'rolled_back', 'cancelled')
         ORDER BY operation.created_at_ms, operation.operation_id",
    )?;
    let mut rows = statement.query([])?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next()? {
        let operation_id = row.get::<_, Uuid>(0)?;
        let state_code = row.get::<_, String>(6)?;
        let state = RenameOperationState::from_storage_code(&state_code)
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let entry_count = strict_usize(row.get::<_, i64>(7)?)?;
        let failure_code = row.get::<_, Option<String>>(9)?;
        validate_stored_failure_code(failure_code.as_deref())?;
        let created_at_ms = row.get::<_, i64>(10)?;
        let updated_at_ms = row.get::<_, i64>(11)?;
        if created_at_ms < 0 || updated_at_ms < created_at_ms {
            return Err(CatalogError::MalformedRenameJournal);
        }
        let root_id = row.get::<_, Uuid>(1)?;
        let owner =
            rename_scope::decode_owner(root_id, &row.get::<_, String>(16)?, row.get(17)?, row.get(18)?)?;
        let lineage = strict_stored_rename_lineage(
            operation_id,
            &row.get::<_, String>(2)?,
            row.get::<_, Option<Uuid>>(3)?,
        )?;
        validate_stored_rename_lineage_parent(
            root_id,
            lineage,
            row.get(12)?,
            row.get::<_, Option<String>>(13)?.as_deref(),
            row.get::<_, Option<String>>(14)?.as_deref(),
            row.get(15)?,
        )?;
        if matches!(lineage, RenameOperationLineage::Undo { .. }) {
            let parent_owner = rename_scope::decode_owner(
                row.get(12)?,
                &row.get::<_, String>(19)?,
                row.get(20)?,
                row.get(21)?,
            )?;
            if !rename_scope::same_scope(owner, parent_owner) {
                return Err(CatalogError::MalformedRenameJournal);
            }
        }
        operations.push((
            entry_count,
            RenameJournalOperationRecord {
                operation_id,
                root_id,
                owner,
                lineage,
                plan_hash: strict_hash(row.get::<_, Vec<u8>>(4)?)?,
                analysis_hash: strict_hash(row.get::<_, Vec<u8>>(5)?)?,
                state,
                revision: strict_u64(row.get::<_, i64>(8)?)?,
                failure_code,
                created_at_ms,
                updated_at_ms,
                entries: Vec::with_capacity(entry_count),
            },
        ));
    }
    Ok(operations)
}

fn load_unresolved_rename_entries(
    connection: &Connection,
    operations: &mut [(usize, RenameJournalOperationRecord)],
) -> Result<(), CatalogError> {
    let operation_indices = operations
        .iter()
        .enumerate()
        .map(|(index, (_, operation))| (operation.operation_id, index))
        .collect::<HashMap<_, _>>();
    let mut statement = connection.prepare(
        "SELECT entries.operation_id, entries.entry_index, entries.publish_order,
                entries.asset_id, entries.location_id, entries.source_path_key,
                entries.target_path_key, entries.staging_path_key,
                entries.source_file_id_key, entries.source_byte_size,
                entries.source_modified_at_seconds, entries.source_modified_at_nanoseconds,
                entries.transition_kind, entries.depends_on_location_id,
                entries.cycle_ordinal, entries.state, entries.post_file_id_key,
                entries.post_byte_size, entries.post_modified_at_seconds,
                entries.post_modified_at_nanoseconds, entries.failure_code,
                entries.updated_at_ms, frozen.root_id, frozen.root_path_key, frozen.directory_file_id_key
         FROM rename_entries AS entries
         LEFT JOIN rename_entry_roots frozen USING(operation_id, location_id)
         JOIN rename_operations AS operations
           ON operations.operation_id = entries.operation_id
         WHERE operations.state NOT IN ('completed', 'rolled_back', 'cancelled')
         ORDER BY operations.created_at_ms, operations.operation_id, entries.entry_index",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let operation_id = row.get::<_, Uuid>(0)?;
        let operation_index = operation_indices
            .get(&operation_id)
            .copied()
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let source_fingerprint = RenameFingerprint::new(
            strict_stored_file_id(&row.get::<_, Vec<u8>>(8)?)?,
            strict_u64(row.get::<_, i64>(9)?)?,
            strict_native_timestamp(row.get(10)?, row.get(11)?)?,
        );
        let failure_code = row.get::<_, Option<String>>(20)?;
        validate_stored_failure_code(failure_code.as_deref())?;
        let state_code = row.get::<_, String>(15)?;
        operations[operation_index]
            .1
            .entries
            .push(RenameJournalEntryRecord {
                entry_index: strict_usize(row.get(1)?)?,
                publish_order: strict_usize(row.get(2)?)?,
                asset_id: row.get(3)?,
                location_id: row.get(4)?,
                root_id: row
                    .get::<_, Option<Uuid>>(22)?
                    .ok_or(CatalogError::MalformedRenameJournal)?,
                root_path_key: row
                    .get::<_, Option<Vec<u8>>>(23)?
                    .map(NativePathKey::from_blob)
                    .transpose()?,
                root_directory_file_id_key: row
                    .get::<_, Option<Vec<u8>>>(24)?
                    .map(|blob| NativeFileIdKey::try_from_blob(&blob))
                    .transpose()?,
                source_path: strict_stored_path(row.get(5)?)?,
                target_path: strict_stored_path(row.get(6)?)?,
                staging_path: strict_stored_path(row.get(7)?)?,
                source_fingerprint,
                transition_kind: rename_transition_from_storage_code(&row.get::<_, String>(12)?)?,
                depends_on_location_id: row.get(13)?,
                cycle_ordinal: row.get::<_, Option<i64>>(14)?.map(strict_usize).transpose()?,
                state: RenameEntryState::from_storage_code(&state_code)
                    .ok_or(CatalogError::MalformedRenameJournal)?,
                post_fingerprint: decode_stored_post_fingerprint(
                    row.get(16)?,
                    row.get(17)?,
                    row.get(18)?,
                    row.get(19)?,
                )?,
                failure_code,
                updated_at_ms: row.get(21)?,
            });
    }
    Ok(())
}

fn validate_loaded_rename_operations(
    operations: &[(usize, RenameJournalOperationRecord)],
) -> Result<(), CatalogError> {
    for (expected_count, operation) in operations {
        let malformed_entry = operation.entries.iter().enumerate().any(|(index, entry)| {
            entry.entry_index != index
                || entry.updated_at_ms < operation.created_at_ms
                || entry.updated_at_ms > operation.updated_at_ms
                || !rename_journal_entry_matches_operation_phase(operation.state, entry.state)
                || (matches!(
                    entry.state,
                    RenameEntryState::Published | RenameEntryState::Catalogued
                ) && entry.post_fingerprint.is_none())
        });
        if operation.entries.len() != *expected_count || malformed_entry {
            return Err(CatalogError::MalformedRenameJournal);
        }
        let prepared_entries = operation
            .entries
            .iter()
            .map(|entry| {
                PreparedRenameEntry::new(
                    entry.asset_id,
                    entry.location_id,
                    entry.source_path.clone(),
                    entry.target_path.clone(),
                    entry.staging_path.clone(),
                    entry.source_fingerprint.clone(),
                    entry.transition_kind,
                    entry.depends_on_location_id,
                    entry.cycle_ordinal,
                    entry.publish_order,
                )
            })
            .collect();
        let prepared = PreparedRenameOperation::new(
            operation.operation_id,
            operation.root_id,
            operation.plan_hash,
            operation.analysis_hash,
            operation.created_at_ms,
            prepared_entries,
        )
        .map_err(|_| CatalogError::MalformedRenameJournal)?;
        validate_loaded_rename_owner(operation, prepared)?;
    }
    Ok(())
}

fn load_completed_rename_entries(
    connection: &Connection,
    operation: &mut RenameJournalOperationRecord,
) -> Result<(), CatalogError> {
    let mut statement = connection.prepare(
        "SELECT entries.entry_index, publish_order, asset_id, entries.location_id,
                source_path_key, target_path_key, staging_path_key,
                source_file_id_key, source_byte_size,
                source_modified_at_seconds, source_modified_at_nanoseconds,
                transition_kind, depends_on_location_id, cycle_ordinal, state,
                post_file_id_key, post_byte_size, post_modified_at_seconds,
                post_modified_at_nanoseconds, failure_code, updated_at_ms,
                frozen.root_id, frozen.root_path_key, frozen.directory_file_id_key
         FROM rename_entries entries
         LEFT JOIN rename_entry_roots frozen USING(operation_id, location_id)
         WHERE entries.operation_id = ?1
         ORDER BY entries.entry_index",
    )?;
    let mut rows = statement.query([operation.operation_id])?;
    while let Some(row) = rows.next()? {
        let source_fingerprint = RenameFingerprint::new(
            strict_stored_file_id(&row.get::<_, Vec<u8>>(7)?)?,
            strict_u64(row.get::<_, i64>(8)?)?,
            strict_native_timestamp(row.get(9)?, row.get(10)?)?,
        );
        let entry_failure_code = row.get::<_, Option<String>>(19)?;
        validate_stored_failure_code(entry_failure_code.as_deref())?;
        let state = RenameEntryState::from_storage_code(&row.get::<_, String>(14)?)
            .ok_or(CatalogError::MalformedRenameJournal)?;
        operation.entries.push(RenameJournalEntryRecord {
            entry_index: strict_usize(row.get(0)?)?,
            publish_order: strict_usize(row.get(1)?)?,
            asset_id: row.get(2)?,
            location_id: row.get(3)?,
            root_id: row
                .get::<_, Option<Uuid>>(21)?
                .ok_or(CatalogError::MalformedRenameJournal)?,
            root_path_key: row
                .get::<_, Option<Vec<u8>>>(22)?
                .map(NativePathKey::from_blob)
                .transpose()?,
            root_directory_file_id_key: row
                .get::<_, Option<Vec<u8>>>(23)?
                .map(|blob| NativeFileIdKey::try_from_blob(&blob))
                .transpose()?,
            source_path: strict_stored_path(row.get(4)?)?,
            target_path: strict_stored_path(row.get(5)?)?,
            staging_path: strict_stored_path(row.get(6)?)?,
            source_fingerprint,
            transition_kind: rename_transition_from_storage_code(&row.get::<_, String>(11)?)?,
            depends_on_location_id: row.get(12)?,
            cycle_ordinal: row.get::<_, Option<i64>>(13)?.map(strict_usize).transpose()?,
            state,
            post_fingerprint: decode_stored_post_fingerprint(
                row.get(15)?,
                row.get(16)?,
                row.get(17)?,
                row.get(18)?,
            )?,
            failure_code: entry_failure_code,
            updated_at_ms: row.get(20)?,
        });
    }
    drop(rows);
    drop(statement);
    Ok(())
}

fn validate_completed_rename_evidence(
    expected_count: usize,
    operation: &RenameJournalOperationRecord,
) -> Result<(), CatalogError> {
    if operation.state != RenameOperationState::Completed
        || operation.failure_code.is_some()
        || operation.entries.len() != expected_count
    {
        return Err(CatalogError::MalformedRenameJournal);
    }
    for (index, entry) in operation.entries.iter().enumerate() {
        if entry.entry_index != index
            || entry.state != RenameEntryState::Completed
            || entry.post_fingerprint.is_none()
            || entry.failure_code.is_some()
            || entry.updated_at_ms < operation.created_at_ms
            || entry.updated_at_ms > operation.updated_at_ms
        {
            return Err(CatalogError::MalformedRenameJournal);
        }
    }
    let prepared_entries = operation
        .entries
        .iter()
        .map(|entry| {
            PreparedRenameEntry::new(
                entry.asset_id,
                entry.location_id,
                entry.source_path.clone(),
                entry.target_path.clone(),
                entry.staging_path.clone(),
                entry.source_fingerprint.clone(),
                entry.transition_kind,
                entry.depends_on_location_id,
                entry.cycle_ordinal,
                entry.publish_order,
            )
        })
        .collect();
    let prepared = PreparedRenameOperation::new(
        operation.operation_id,
        operation.root_id,
        operation.plan_hash,
        operation.analysis_hash,
        operation.created_at_ms,
        prepared_entries,
    )
    .map_err(|_| CatalogError::MalformedRenameJournal)?;
    validate_loaded_rename_owner(operation, prepared)?;
    Ok(())
}

fn validate_loaded_rename_owner(
    operation: &RenameJournalOperationRecord,
    prepared: PreparedRenameOperation,
) -> Result<(), CatalogError> {
    use atlas_rename_core::{RenameEntryRoot, RenameOwner};
    for entry in &operation.entries {
        if entry.root_id.is_nil()
            || entry
                .root_path_key
                .as_ref()
                .is_some_and(|path| path.kind() != NativePathKind::Absolute)
        {
            return Err(CatalogError::MalformedRenameJournal);
        }
    }
    match operation.owner {
        RenameOwner::Root(root)
            if root == operation.root_id && operation.entries.iter().all(|entry| entry.root_id == root) =>
        {
            Ok(())
        }
        RenameOwner::SourceQuery(context)
            if operation
                .entries
                .iter()
                .all(|entry| entry.root_path_key.is_some()) =>
        {
            let roots = operation
                .entries
                .iter()
                .map(|entry| RenameEntryRoot {
                    location_id: entry.location_id,
                    root_id: entry.root_id,
                })
                .collect();
            let scoped = prepared
                .with_source_query(context, roots)
                .map_err(|_| CatalogError::MalformedRenameJournal)?;
            if scoped.root_id() != operation.root_id {
                return Err(CatalogError::MalformedRenameJournal);
            }
            Ok(())
        }
        _ => Err(CatalogError::MalformedRenameJournal),
    }
}

const fn rename_journal_entry_matches_operation_phase(
    operation_state: RenameOperationState,
    entry_state: RenameEntryState,
) -> bool {
    use RenameEntryState::{
        Cancelled, Catalogued, Completed, NeedsAttention, Planned, Published, RolledBack, RollingBack, Staged,
    };
    use RenameOperationState::{
        CatalogPending, NeedsAttention as OperationNeedsAttention, Prepared, Publishing,
        RollingBack as OperationRollingBack, Staging,
    };

    match operation_state {
        Prepared => matches!(entry_state, Planned),
        Staging => matches!(entry_state, Planned | Staged | NeedsAttention),
        Publishing => matches!(entry_state, Staged | Published | NeedsAttention),
        CatalogPending => matches!(entry_state, Published | Catalogued | NeedsAttention),
        OperationRollingBack => matches!(
            entry_state,
            Planned | Staged | Published | Catalogued | RollingBack | RolledBack | Cancelled | NeedsAttention
        ),
        OperationNeedsAttention => !matches!(entry_state, Completed),
        _ => false,
    }
}

fn decode_stored_post_fingerprint(
    file_id: Option<Vec<u8>>,
    byte_size: Option<i64>,
    seconds: Option<i64>,
    nanoseconds: Option<i64>,
) -> Result<Option<RenameFingerprint>, CatalogError> {
    match (file_id, byte_size, seconds, nanoseconds) {
        (None, None, None, None) => Ok(None),
        (Some(file_id), Some(byte_size), Some(seconds), Some(nanoseconds)) => {
            Ok(Some(RenameFingerprint::new(
                strict_stored_file_id(&file_id)?,
                strict_u64(byte_size)?,
                strict_native_timestamp(seconds, nanoseconds)?,
            )))
        }
        _ => Err(CatalogError::MalformedRenameJournal),
    }
}

pub fn user_rename_operation_from_row(
    row: &rusqlite::Row<'_>,
    scope: rename_query_history::HistoryScope,
) -> Result<UserRenameOperation, CatalogError> {
    let operation_id = row.get::<_, Uuid>(0)?;
    let root_id = row.get::<_, Uuid>(1)?;
    let operation_kind = row.get::<_, String>(2)?;
    let parent_operation_id = row.get::<_, Option<Uuid>>(3)?;
    let state = RenameOperationState::from_storage_code(&row.get::<_, String>(4)?)
        .ok_or(CatalogError::MalformedRenameJournal)?;
    let entry_count = strict_usize(row.get::<_, i64>(5)?)?;
    let revision = strict_u64(row.get::<_, i64>(6)?)?;
    let created_at_ms = row.get::<_, i64>(7)?;
    let updated_at_ms = row.get::<_, i64>(8)?;
    let failure_code = row.get::<_, Option<String>>(9)?;
    let actual_entry_count = strict_usize(row.get::<_, i64>(10)?)?;
    let phase_mismatch_count = strict_usize(row.get::<_, i64>(11)?)?;
    let malformed_post_fingerprint_count = strict_usize(row.get::<_, i64>(12)?)?;
    let unsafe_resume_entry_count = strict_usize(row.get::<_, i64>(13)?)?;
    let blocking_undo_count = strict_usize(row.get::<_, i64>(14)?)?;
    let parent_root_id = row.get::<_, Option<Uuid>>(15)?;
    let parent_state = row.get::<_, Option<String>>(16)?;
    let parent_kind = row.get::<_, Option<String>>(17)?;
    let parent_parent_operation_id = row.get::<_, Option<Uuid>>(18)?;

    if operation_id.is_nil()
        || root_id.is_nil()
        || entry_count == 0
        || actual_entry_count != entry_count
        || phase_mismatch_count != 0
        || malformed_post_fingerprint_count != 0
        || created_at_ms < 0
        || updated_at_ms < created_at_ms
    {
        return Err(CatalogError::MalformedRenameJournal);
    }
    let owner = rename_scope::decode_owner(root_id, &row.get::<_, String>(19)?, row.get(20)?, row.get(21)?)?;
    if !scope.matches(owner) {
        return Err(CatalogError::MalformedRenameJournal);
    }
    validate_stored_failure_code(failure_code.as_deref())?;
    let lineage = strict_stored_rename_lineage(operation_id, &operation_kind, parent_operation_id)?;
    if matches!(lineage, RenameOperationLineage::Undo { .. }) {
        let parent_owner = rename_scope::decode_owner(
            parent_root_id.ok_or(CatalogError::MalformedRenameJournal)?,
            &row.get::<_, String>(22)?,
            row.get(23)?,
            row.get(24)?,
        )?;
        if !rename_scope::same_scope(owner, parent_owner) {
            return Err(CatalogError::MalformedRenameJournal);
        }
    }
    validate_stored_rename_lineage_parent(
        root_id,
        lineage,
        parent_root_id,
        parent_state.as_deref(),
        parent_kind.as_deref(),
        parent_parent_operation_id,
    )?;
    if blocking_undo_count > 1
        || (blocking_undo_count != 0
            && (lineage != RenameOperationLineage::Forward || state != RenameOperationState::Completed))
        || (state == RenameOperationState::Completed
            && (failure_code.is_some() || unsafe_resume_entry_count != 0))
    {
        return Err(CatalogError::MalformedRenameJournal);
    }

    let action = match state {
        RenameOperationState::NeedsAttention => match scope {
            rename_query_history::HistoryScope::Root(_) => UserRenameOperationAction::ReviewRoot,
            rename_query_history::HistoryScope::SourceQuery(_) => {
                UserRenameOperationAction::ReviewSourceQuery
            }
        },
        RenameOperationState::Prepared
        | RenameOperationState::Staging
        | RenameOperationState::Publishing
        | RenameOperationState::CatalogPending
        | RenameOperationState::RollingBack
            if failure_code.is_none()
                && unsafe_resume_entry_count == 0
                && lineage != RenameOperationLineage::Legacy =>
        {
            UserRenameOperationAction::Resume
        }
        RenameOperationState::Completed
            if lineage == RenameOperationLineage::Forward && blocking_undo_count == 0 =>
        {
            UserRenameOperationAction::Undo
        }
        _ => UserRenameOperationAction::None,
    };
    Ok(UserRenameOperation {
        operation_id,
        lineage,
        state,
        entry_count,
        revision,
        created_at_ms,
        updated_at_ms,
        action,
    })
}

fn strict_stored_rename_lineage(
    operation_id: Uuid,
    operation_kind: &str,
    parent_operation_id: Option<Uuid>,
) -> Result<RenameOperationLineage, CatalogError> {
    RenameOperationLineage::from_storage_fields(operation_id, operation_kind, parent_operation_id)
        .ok_or(CatalogError::MalformedRenameJournal)
}

fn validate_stored_rename_lineage_parent(
    root_id: Uuid,
    lineage: RenameOperationLineage,
    parent_root_id: Option<Uuid>,
    parent_state: Option<&str>,
    parent_kind: Option<&str>,
    parent_parent_operation_id: Option<Uuid>,
) -> Result<(), CatalogError> {
    let RenameOperationLineage::Undo { parent_operation_id } = lineage else {
        return if parent_root_id.is_none()
            && parent_state.is_none()
            && parent_kind.is_none()
            && parent_parent_operation_id.is_none()
        {
            Ok(())
        } else {
            Err(CatalogError::MalformedRenameJournal)
        };
    };
    let parent_root_id = parent_root_id.ok_or(CatalogError::MalformedRenameJournal)?;
    let parent_state = parent_state
        .and_then(RenameOperationState::from_storage_code)
        .ok_or(CatalogError::MalformedRenameJournal)?;
    let parent_kind = parent_kind.ok_or(CatalogError::MalformedRenameJournal)?;
    let parent_lineage =
        strict_stored_rename_lineage(parent_operation_id, parent_kind, parent_parent_operation_id)?;
    if parent_root_id != root_id
        || parent_state != RenameOperationState::Completed
        || parent_lineage != RenameOperationLineage::Forward
    {
        return Err(CatalogError::MalformedRenameJournal);
    }
    Ok(())
}

fn strict_stored_path(blob: Vec<u8>) -> Result<NativePathKey, CatalogError> {
    NativePathKey::from_blob(blob).map_err(|_| CatalogError::MalformedRenameJournal)
}

fn strict_stored_file_id(blob: &[u8]) -> Result<NativeFileIdKey, CatalogError> {
    NativeFileIdKey::try_from_blob(blob).map_err(|_| CatalogError::MalformedRenameJournal)
}

fn validate_prepared_rename_lineage(
    transaction: &Transaction<'_>,
    operation: &PreparedRenameOperation,
) -> Result<(), CatalogError> {
    let RenameOperationLineage::Undo { parent_operation_id } = operation.lineage() else {
        return if operation.lineage() == RenameOperationLineage::Forward {
            Ok(())
        } else {
            Err(CatalogError::RenameUndoParentInvalid)
        };
    };
    if parent_operation_id.is_nil() || parent_operation_id == operation.operation_id() {
        return Err(CatalogError::RenameUndoParentInvalid);
    }
    let parent = transaction
        .query_row(
            "SELECT root_id, state, operation_kind, parent_operation_id
             FROM rename_operations WHERE operation_id = ?1",
            [parent_operation_id],
            |row| {
                Ok((
                    row.get::<_, Uuid>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<Uuid>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((parent_root_id, parent_state, parent_kind, parent_parent_id)) = parent else {
        return Err(CatalogError::RenameUndoParentInvalid);
    };
    let parent_lineage =
        RenameOperationLineage::from_storage_fields(parent_operation_id, &parent_kind, parent_parent_id)
            .ok_or(CatalogError::MalformedRenameJournal)?;
    let parent_state =
        RenameOperationState::from_storage_code(&parent_state).ok_or(CatalogError::MalformedRenameJournal)?;
    if parent_root_id != operation.root_id()
        || parent_state != RenameOperationState::Completed
        || parent_lineage != RenameOperationLineage::Forward
    {
        return Err(CatalogError::RenameUndoParentInvalid);
    }
    let duplicate = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM rename_operations
           WHERE operation_kind = 'undo' AND parent_operation_id = ?1
             AND state NOT IN ('cancelled', 'rolled_back')
         )",
        [parent_operation_id],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if duplicate {
        return Err(CatalogError::RenameUndoAlreadyExists);
    }
    Ok(())
}

fn validate_prepared_rename_catalogue_bindings(
    transaction: &Transaction<'_>,
    operation: &PreparedRenameOperation,
) -> Result<(), CatalogError> {
    let mut statement = transaction.prepare(
        "SELECT entries.entry_index, locations.asset_id, locations.root_id,
                roots.path_key, locations.relative_path_key, locations.file_id_key,
                locations.byte_size, locations.modified_at
         FROM rename_entries AS entries
         JOIN asset_locations AS locations ON locations.location_id = entries.location_id
         JOIN roots ON roots.id = locations.root_id
         WHERE entries.operation_id = ?1
         ORDER BY entries.entry_index",
    )?;
    let mut rows = statement.query([operation.operation_id()])?;
    let mut matched = 0_usize;
    while let Some(row) = rows.next()? {
        let entry_index = strict_usize(row.get(0)?)?;
        let entry = operation
            .entries()
            .get(entry_index)
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let root_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(3)?)?;
        let relative_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(4)?)?;
        if root_key.kind() != NativePathKind::Absolute || relative_key.kind() != NativePathKind::Relative {
            return Err(CatalogError::RenameSourceChanged {
                location_id: entry.location_id(),
            });
        }
        let actual_source =
            NativePathKey::from_absolute_path(&root_key.to_path_buf()?.join(relative_key.to_path_buf()?))?;
        let file_id_blob = row.get::<_, Option<Vec<u8>>>(5)?;
        let file_id_matches = file_id_blob
            .as_deref()
            .map(NativeFileIdKey::try_from_blob)
            .transpose()?
            .as_ref()
            .is_some_and(|file_id| file_id == entry.source_fingerprint().file_id());
        let byte_size = strict_u64(row.get(6)?)?;
        let modified_at_ms = row.get::<_, i64>(7)?;
        let expected_modified_at_ms = timestamp_to_milliseconds(entry.source_fingerprint().modified_at())?;
        if row.get::<_, Uuid>(1)? != entry.asset_id()
            || Some(row.get::<_, Uuid>(2)?) != operation.entry_root(entry.location_id())
            || actual_source != *entry.source_path()
            || !file_id_matches
            || byte_size != entry.source_fingerprint().byte_size()
            || modified_at_ms != expected_modified_at_ms
        {
            return Err(CatalogError::RenameSourceChanged {
                location_id: entry.location_id(),
            });
        }
        matched += 1;
    }
    if matched != operation.entries().len() {
        let location_id = operation
            .entries()
            .get(matched)
            .map_or(Uuid::nil(), PreparedRenameEntry::location_id);
        return Err(CatalogError::RenameSourceChanged { location_id });
    }
    Ok(())
}

const fn rename_transition_storage_code(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Unchanged => "unchanged",
        TransitionKind::CaseOnly => "case_only",
        TransitionKind::Rename => "rename",
    }
}

fn rename_transition_from_storage_code(code: &str) -> Result<TransitionKind, CatalogError> {
    match code {
        "case_only" => Ok(TransitionKind::CaseOnly),
        "rename" => Ok(TransitionKind::Rename),
        _ => Err(CatalogError::MalformedRenameJournal),
    }
}

fn finalize_terminal_rename_entries(
    transaction: &Transaction<'_>,
    operation_id: Uuid,
    expected_state: RenameOperationState,
    next_state: RenameOperationState,
    updated_at_ms: i64,
) -> Result<(), CatalogError> {
    if expected_state == next_state || !next_state.is_terminal() {
        return Ok(());
    }
    let entry_count = strict_usize(transaction.query_row(
        "SELECT entry_count FROM rename_operations WHERE operation_id = ?1",
        [operation_id],
        |row| row.get::<_, i64>(0),
    )?)?;
    let valid_entries = match next_state {
        RenameOperationState::Cancelled => transaction.execute(
            "UPDATE rename_entries SET state = 'cancelled', updated_at_ms = ?1
             WHERE operation_id = ?2 AND state = 'planned' AND updated_at_ms <= ?1",
            params![updated_at_ms, operation_id],
        )?,
        RenameOperationState::Completed => transaction.execute(
            "UPDATE rename_entries SET state = 'completed', updated_at_ms = ?1
             WHERE operation_id = ?2 AND state = 'catalogued' AND updated_at_ms <= ?1",
            params![updated_at_ms, operation_id],
        )?,
        RenameOperationState::RolledBack => {
            let count = strict_usize(transaction.query_row(
                "SELECT COUNT(*) FROM rename_entries
                 WHERE operation_id = ?1 AND state IN ('rolled_back', 'cancelled')
                   AND updated_at_ms <= ?2",
                params![operation_id, updated_at_ms],
                |row| row.get::<_, i64>(0),
            )?)?;
            if count == entry_count {
                transaction.execute(
                    "UPDATE rename_entries SET updated_at_ms = ?1 WHERE operation_id = ?2",
                    params![updated_at_ms, operation_id],
                )?;
            }
            count
        }
        _ => entry_count,
    };
    if valid_entries != entry_count {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    Ok(())
}

fn validate_rename_operation_phase_boundary(
    transaction: &Transaction<'_>,
    operation_id: Uuid,
    expected_state: RenameOperationState,
    next_state: RenameOperationState,
) -> Result<(), CatalogError> {
    let required_entry_state = match (expected_state, next_state) {
        (RenameOperationState::Staging, RenameOperationState::Publishing) => Some(RenameEntryState::Staged),
        (RenameOperationState::Publishing, RenameOperationState::CatalogPending) => {
            Some(RenameEntryState::Published)
        }
        _ => None,
    };
    let Some(required_entry_state) = required_entry_state else {
        return Ok(());
    };
    let incomplete = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM rename_entries
           WHERE operation_id = ?1 AND state != ?2
         )",
        params![operation_id, required_entry_state.storage_code()],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if incomplete {
        return Err(CatalogError::RenameCheckpointConflict { operation_id });
    }
    Ok(())
}

fn rename_operation_allows_entry_checkpoint(
    operation_state: RenameOperationState,
    expected_entry_state: RenameEntryState,
    next_entry_state: RenameEntryState,
) -> bool {
    use RenameEntryState::{
        Cancelled, Catalogued, Completed, NeedsAttention, Planned, Published, RolledBack, RollingBack, Staged,
    };
    use RenameOperationState::{
        CatalogPending, NeedsAttention as OperationNeedsAttention, Prepared, Publishing,
        RollingBack as OperationRollingBack, Staging,
    };

    match operation_state {
        Prepared => expected_entry_state == Planned && next_entry_state == Planned,
        Staging => {
            matches!(expected_entry_state, Planned | Staged)
                && matches!(next_entry_state, Staged | NeedsAttention)
        }
        Publishing => {
            matches!(expected_entry_state, Staged | Published)
                && matches!(next_entry_state, Published | NeedsAttention)
        }
        CatalogPending => {
            matches!(expected_entry_state, Published | Catalogued)
                && matches!(next_entry_state, Catalogued | NeedsAttention)
        }
        OperationRollingBack => match expected_entry_state {
            Planned => matches!(next_entry_state, Cancelled | NeedsAttention),
            Staged | Published => matches!(next_entry_state, RollingBack | NeedsAttention),
            RollingBack => matches!(next_entry_state, RolledBack | NeedsAttention),
            Cancelled | RolledBack => next_entry_state == expected_entry_state,
            Catalogued | NeedsAttention => next_entry_state == NeedsAttention,
            Completed => false,
        },
        OperationNeedsAttention => {
            expected_entry_state == NeedsAttention && next_entry_state == NeedsAttention
        }
        _ => false,
    }
}

const fn decode_cursor_hex_nibble(byte: u8) -> Result<u8, CatalogError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(CatalogError::InvalidRenameOperationQuery),
    }
}

fn validate_failure_code(code: Option<&str>) -> Result<(), CatalogError> {
    if code.is_some_and(|value| {
        value.is_empty()
            || value.len() > 64
            || !value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
            })
    }) {
        return Err(CatalogError::InvalidRenameFailureCode);
    }
    Ok(())
}

fn validate_stored_failure_code(code: Option<&str>) -> Result<(), CatalogError> {
    validate_failure_code(code).map_err(|_| CatalogError::MalformedRenameJournal)
}
