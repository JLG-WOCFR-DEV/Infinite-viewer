//! Durable forward execution for native batch renames.
//!
//! Filesystem publication and the catalogue/FTS journal commit form one recoverable saga: native
//! moves are checkpointed individually, then one `SQLite` transaction updates locations and closes
//! the operation. Native paths never cross this crate's API as strings and are never included in
//! errors.

#![deny(missing_docs)]

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_catalog_store::{
    CatalogError, CatalogStore, RenameJournalEntryRecord, RenameJournalOperationRecord,
};
use atlas_native_path_key::{NativePathKey, NativePathKeyError};
use atlas_rename_core::{
    MAX_RENAME_BATCH_ENTRIES, MissingValuePolicy, ParseError, PixelDimensions, PlanError, PlanOptions,
    PreparedRenameEntry, PreparedRenameOperation, RenameCandidate, RenameEntryRoot, RenameEntryState,
    RenameFingerprint, RenameOperationState, RenameOwner, RenameSnapshot, RenameValues,
    SourceQueryRenameContext, UndoRenameCandidate, VariableMap, parse_template, plan_renames,
    plan_undo_rename,
};
use atlas_rename_fs::{
    MAX_PREFLIGHT_DIRECTORY_ENTRIES, NativeRenameMutationError, NativeRenamePreflightError, RenamePathState,
    fingerprint_regular_file, inspect_rename_path, preflight_rename, publish_rename_entry,
    restage_published_rename_entry, restore_staged_rename_entry, stage_rename_entry,
};
use thiserror::Error;
use uuid::Uuid;

/// Clock used for durable journal checkpoints.
///
/// Production uses [`SystemJournalClock`]. Tests can inject deterministic or fault-aware clocks
/// without changing filesystem behavior.
pub trait JournalClock {
    /// Returns Unix time in milliseconds.
    ///
    /// # Errors
    ///
    /// Returns an error when the clock cannot produce a non-negative, representable value.
    fn now_ms(&mut self) -> Result<i64, RenameExecutionError>;
}

/// Production wall clock for journal timestamps.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemJournalClock;

impl JournalClock for SystemJournalClock {
    fn now_ms(&mut self) -> Result<i64, RenameExecutionError> {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RenameExecutionError::ClockUnavailable)?;
        i64::try_from(elapsed.as_millis()).map_err(|_| RenameExecutionError::ClockUnavailable)
    }
}

/// Durable result after every file and catalogue location reached the final target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenamePublicationReceipt {
    /// Persistent operation identifier.
    pub operation_id: Uuid,
    /// Final optimistic journal revision.
    pub revision: u64,
    /// Always [`RenameOperationState::Completed`] for a successful forward execution.
    pub state: RenameOperationState,
    /// Number of filesystem entries published.
    pub published_entries: usize,
}

/// Durable result after a pre-catalogue rename was cancelled or fully restored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenameRollbackReceipt {
    /// Persistent operation identifier.
    pub operation_id: Uuid,
    /// Final optimistic journal revision.
    pub revision: u64,
    /// [`RenameOperationState::Cancelled`] before mutation or
    /// [`RenameOperationState::RolledBack`] after restoration.
    pub state: RenameOperationState,
    /// Number of entries closed by cancellation or restoration.
    pub closed_entries: usize,
}

/// Opaque catalogue selection submitted for a native batch-rename preview.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatchRenameSelection {
    /// Persistent asset identifier.
    pub asset_id: Uuid,
    /// Opaque persistent location capability previously returned by browse.
    pub location_id: Uuid,
}

/// One redacted row shown in a batch-rename preview.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchRenamePreviewEntry {
    /// Persistent asset identifier.
    pub asset_id: Uuid,
    /// Opaque persistent location capability.
    pub location_id: Uuid,
    /// Lossy display-only source leaf; never used as an identity or mutation input.
    pub source_name: String,
    /// Lossy display-only target leaf; never used as an identity or mutation input.
    pub target_name: String,
}

/// Native preflight plus the redacted rows required for explicit user confirmation.
///
/// This type intentionally does not implement `Debug` or Serde because the prepared operation
/// retains native path capabilities. Callers may serialize only [`Self::entries`], operation ID and
/// the two confirmation hashes.
pub struct PreparedBatchRename {
    operation: PreparedRenameOperation,
    entries: Box<[BatchRenamePreviewEntry]>,
}

impl PreparedBatchRename {
    /// Returns the durable operation identifier that also acts as the opaque preview token.
    #[must_use]
    pub const fn operation_id(&self) -> Uuid {
        self.operation.operation_id()
    }

    /// Returns the deterministic plan hash confirmed by the preview.
    #[must_use]
    pub const fn plan_hash(&self) -> [u8; 32] {
        self.operation.plan_hash()
    }

    /// Returns the native collision-analysis hash confirmed by the preview.
    #[must_use]
    pub const fn analysis_hash(&self) -> [u8; 32] {
        self.operation.analysis_hash()
    }

    /// Returns display-only preview rows without exposing native path capabilities.
    #[must_use]
    pub fn entries(&self) -> &[BatchRenamePreviewEntry] {
        &self.entries
    }

    /// Consumes the preview and returns the exact operation accepted by the journaled executor.
    #[must_use]
    pub fn into_operation(self) -> PreparedRenameOperation {
        self.operation
    }
}

/// Aggregate result of the mandatory rename-journal pass performed before the desktop shell is
/// exposed.
///
/// Contradictory native evidence is not a process failure: the affected operation is fenced into
/// `needs_attention`, or cancelled when it was still prepared and no filesystem mutation had
/// started. Catalogue, clock, or native observation failures still abort the pass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RenameStartupRecoveryReport {
    /// Operations whose filesystem publication and catalogue commit were completed.
    pub recovered: usize,
    /// Prepared operations safely cancelled before their first filesystem mutation.
    pub cancelled: usize,
    /// Interrupted rollbacks whose original names were restored.
    pub rolled_back: usize,
    /// Mutated operations retained for explicit human attention instead of being guessed.
    pub attention_required: usize,
}

/// Redacted, root-scoped report for one persisted rename operation.
///
/// Only display leaves and opaque catalogue identities cross this boundary. Native parent paths,
/// staging names, fingerprints, hashes and durable failure codes remain private to Rust.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameOperationReport {
    /// Opaque durable operation identifier.
    pub operation_id: Uuid,
    /// Library root that owns the operation.
    pub root_id: Uuid,
    /// Current durable operation state.
    pub state: RenameOperationState,
    /// Current optimistic journal revision.
    pub revision: u64,
    /// Last durable operation update in Unix milliseconds.
    pub updated_at_ms: i64,
    /// Whether the operation-level journal requires explicit human attention.
    pub attention_required: bool,
    /// Exhaustive journal entries ordered by immutable entry index.
    pub entries: Vec<RenameOperationReportEntry>,
}

/// One redacted line in a persisted rename report.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameOperationReportEntry {
    /// Immutable zero-based journal entry index.
    pub entry_index: usize,
    /// Persistent asset identity.
    pub asset_id: Uuid,
    /// Persistent location identity.
    pub location_id: Uuid,
    /// Display-only source leaf with controls neutralized.
    pub source_name: String,
    /// Display-only target leaf with controls neutralized.
    pub target_name: String,
    /// Current durable entry state.
    pub state: RenameEntryState,
    /// Last durable entry update in Unix milliseconds.
    pub updated_at_ms: i64,
    /// Whether this exact entry carries durable attention evidence.
    pub attention_required: bool,
}

/// Loads one exhaustive, redacted report for a root-owned actionable or completed operation.
///
/// Completed entries are read through the strict terminal-evidence validator. Non-terminal entries
/// are read through the same validated journal snapshot used by recovery. Cancelled and rolled-back
/// operations intentionally return `None`, as their private terminal paths are not needed for a
/// safe user action.
///
/// # Errors
///
/// Returns a catalogue error for malformed journal evidence, or a redacted path error when a
/// current-platform display leaf cannot be decoded.
pub fn rename_operation_report(
    store: &mut CatalogStore,
    root_id: Uuid,
    operation_id: Uuid,
) -> Result<Option<RenameOperationReport>, RenameExecutionError> {
    let Some(status) = store.rename_operation_status(root_id, operation_id)? else {
        return Ok(None);
    };
    let operation = if status.state == RenameOperationState::Completed {
        store.completed_rename_operation_evidence(operation_id)?
    } else if status.state.is_terminal() {
        None
    } else {
        store
            .load_unresolved_rename_operations()?
            .into_iter()
            .find(|operation| operation.operation_id == operation_id && operation.root_id == root_id)
    };
    let Some(operation) = operation else {
        return Ok(None);
    };
    let entries = operation
        .entries
        .iter()
        .map(redacted_report_entry)
        .collect::<Result<Vec<_>, RenameExecutionError>>()?;
    Ok(Some(RenameOperationReport {
        operation_id,
        root_id,
        state: operation.state,
        revision: operation.revision,
        updated_at_ms: operation.updated_at_ms,
        attention_required: operation.failure_code.is_some()
            || operation.state == RenameOperationState::NeedsAttention,
        entries,
    }))
}

/// Redacted aggregate report with explicit query ownership and frozen physical roots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceQueryRenameReport {
    /// Semantic query owner; never a root identifier.
    pub query_id: Uuid,
    /// Opaque operation identity.
    pub operation_id: Uuid,
    /// Current durable state.
    pub state: RenameOperationState,
    /// Current journal revision.
    pub revision: u64,
    /// Last durable update timestamp.
    pub updated_at_ms: i64,
    /// Whether automatic recovery requires human intervention.
    pub attention_required: bool,
    /// Exhaustive lines with each entry's actual root identity.
    pub entries: Vec<SourceQueryRenameReportEntry>,
}

/// A redacted aggregate entry whose root is frozen independently of current membership.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceQueryRenameReportEntry {
    /// Actual catalogue root of this physical entry.
    pub root_id: Uuid,
    /// Display leaves, stable identities and durable state without native capabilities.
    pub entry: RenameOperationReportEntry,
}

/// Reads a report in the query namespace, even after sources leave that query.
///
/// # Errors
/// Rejects malformed journal evidence and unsupported native display leaves.
pub fn source_query_rename_operation_report(
    store: &mut CatalogStore,
    query_id: Uuid,
    operation_id: Uuid,
) -> Result<Option<SourceQueryRenameReport>, RenameExecutionError> {
    let Some(status) = store.source_query_rename_operation_status(query_id, operation_id)? else {
        return Ok(None);
    };
    let operation = if status.state == RenameOperationState::Completed {
        store.completed_rename_operation_evidence(operation_id)?
    } else if status.state.is_terminal() {
        None
    } else {
        store
            .load_unresolved_rename_operations()?
            .into_iter()
            .find(|operation| operation.operation_id == operation_id)
    };
    let Some(operation) = operation else {
        return Ok(None);
    };
    if !matches!(operation.owner, RenameOwner::SourceQuery(context) if context.query_id == query_id) {
        return Err(CatalogError::MalformedRenameJournal.into());
    }
    let entries = operation
        .entries
        .iter()
        .map(|entry| {
            Ok(SourceQueryRenameReportEntry {
                root_id: entry.root_id,
                entry: redacted_report_entry(entry)?,
            })
        })
        .collect::<Result<Vec<_>, RenameExecutionError>>()?;
    Ok(Some(SourceQueryRenameReport {
        query_id,
        operation_id,
        state: operation.state,
        revision: operation.revision,
        updated_at_ms: operation.updated_at_ms,
        attention_required: operation.failure_code.is_some()
            || operation.state == RenameOperationState::NeedsAttention,
        entries,
    }))
}

fn redacted_report_entry(
    entry: &RenameJournalEntryRecord,
) -> Result<RenameOperationReportEntry, RenameExecutionError> {
    Ok(RenameOperationReportEntry {
        entry_index: entry.entry_index,
        asset_id: entry.asset_id,
        location_id: entry.location_id,
        source_name: display_leaf(&entry.source_path)?,
        target_name: display_leaf(&entry.target_path)?,
        state: entry.state,
        updated_at_ms: entry.updated_at_ms,
        attention_required: entry.failure_code.is_some() || entry.state == RenameEntryState::NeedsAttention,
    })
}

/// Fail-closed forward-execution failure without native path contents.
#[derive(Debug, Error)]
pub enum RenameExecutionError {
    /// The production or injected journal clock is unavailable.
    #[error("rename journal clock is unavailable")]
    ClockUnavailable,
    /// The requested root, asset or location identifier is nil or belongs to another root.
    #[error("rename preview selection identity is invalid")]
    InvalidSelectionIdentity,
    /// The selected source no longer matches the catalogue identity fence.
    #[error("rename preview source changed since it was indexed")]
    SourceChanged,
    /// The selected catalogue location has no stable native file identity.
    #[error("rename preview requires a stable native file identity")]
    SourceIdentityUnavailable,
    /// The template syntax is invalid.
    #[error("rename preview template is invalid")]
    PreviewTemplate(#[source] ParseError),
    /// Deterministic planning rejected the requested batch.
    #[error("rename preview planning failed")]
    PreviewPlan(#[source] PlanError),
    /// Native collision and filesystem validation rejected the preview.
    #[error("rename preview native preflight failed")]
    PreviewPreflight(#[source] NativeRenamePreflightError),
    /// An exact native path could not be represented or decoded on this platform.
    #[error("rename preview native path is invalid")]
    PreviewPath(#[source] NativePathKeyError),
    /// A source directory could not be enumerated completely.
    #[error("rename preview directory snapshot failed")]
    PreviewIo(#[source] std::io::Error),
    /// A source directory exceeds the bounded preview snapshot limit.
    #[error("rename preview directory exceeds its entry limit")]
    PreviewDirectoryTooLarge,
    /// No non-terminal journal operation has the requested identifier.
    #[error("rename journal operation was not found")]
    OperationNotFound,
    /// The completed operation and its inverse cannot share one durable identifier.
    #[error("rename undo operation identity is invalid")]
    InvalidUndoOperationIdentity,
    /// Completed journal evidence cannot form an exact inverse operation.
    #[error("rename undo evidence is incomplete")]
    InvalidUndoEvidence,
    /// Pure inverse planning rejected contradictory terminal evidence.
    #[error("rename undo planning failed")]
    UndoPlan(#[source] PlanError),
    /// Current filesystem evidence no longer permits the exact inverse operation.
    #[error("rename undo preflight failed")]
    UndoPreflight(#[source] NativeRenamePreflightError),
    /// Exact recovery evidence is contradictory and the journal was fenced from automatic work.
    #[error("rename recovery requires explicit attention")]
    RecoveryConflict,
    /// A previewed source or private staging name changed before journal insertion.
    #[error("rename execution preview is stale")]
    ExecutionPreviewStale,
    /// The requested operation was already published into the catalogue and requires Undo rather
    /// than a pre-completion rollback.
    #[error("completed rename requires a new undo operation")]
    RollbackRequiresUndo,
    /// Exact rollback evidence is contradictory and the journal was fenced from automatic work.
    #[error("rename rollback requires explicit attention")]
    RollbackConflict,
    /// A path could not be observed reliably during recovery.
    #[error("rename recovery observation failed for entry {entry_index}")]
    Inspect {
        /// Immutable entry index in the journal.
        entry_index: usize,
        /// Redacted native failure.
        #[source]
        source: NativeRenameMutationError,
    },
    /// The immutable plan could not be inserted or a durable checkpoint failed.
    #[error("rename journal checkpoint failed")]
    Catalog(#[source] CatalogError),
    /// One source could not be moved to its private staging name.
    #[error("rename staging mutation failed for entry {entry_index}")]
    Stage {
        /// Immutable entry index in the journal.
        entry_index: usize,
        /// Redacted native failure.
        #[source]
        source: NativeRenameMutationError,
    },
    /// One staged file could not be published at its final target.
    #[error("rename publication mutation failed for entry {entry_index}")]
    Publish {
        /// Immutable entry index in the journal.
        entry_index: usize,
        /// Redacted native failure.
        #[source]
        source: NativeRenameMutationError,
    },
    /// One published file could not be moved back to its private staging name.
    #[error("rename rollback re-staging failed for entry {entry_index}")]
    RollbackRestage {
        /// Immutable entry index in the journal.
        entry_index: usize,
        /// Redacted native failure.
        #[source]
        source: NativeRenameMutationError,
    },
    /// One staged file could not be restored to its original source name.
    #[error("rename rollback restoration failed for entry {entry_index}")]
    RollbackRestore {
        /// Immutable entry index in the journal.
        entry_index: usize,
        /// Redacted native failure.
        #[source]
        source: NativeRenameMutationError,
    },
}

impl From<CatalogError> for RenameExecutionError {
    fn from(error: CatalogError) -> Self {
        Self::Catalog(error)
    }
}

/// Resolves catalogue capabilities, snapshots current native occupancy and prepares an exact,
/// confirmable batch rename without mutating files or the journal.
///
/// The catalogue root and location identities are verified for every selection. Each file is then
/// reopened without following its final symlink/reparse component and compared with the indexed
/// native File ID, byte size and millisecond timestamp. Planning uses exact OS-native path keys;
/// only leaf names are retained for display.
///
/// # Errors
///
/// Returns a redacted [`RenameExecutionError`] for invalid selections, stale catalogue evidence,
/// incomplete directory enumeration, template/rendering failures, collisions or native preflight
/// failures. No journal or filesystem mutation occurs on error.
pub fn prepare_batch_rename(
    store: &CatalogStore,
    root_id: Uuid,
    selections: &[BatchRenameSelection],
    template_source: &str,
    operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    prepare_batch_rename_scoped(
        store,
        root_id,
        selections,
        template_source,
        operation_id,
        created_at_ms,
        None,
    )
}

/// Prepares one physical plan across all explicitly selected aggregate locations.
/// Verified overlapping paths consume one sequence value; distinct copies remain separate.
///
/// # Errors
/// Rejects stale context, invalid depth/membership, changed files and the existing plan/preflight errors.
pub fn prepare_source_query_batch_rename(
    store: &CatalogStore,
    context: SourceQueryRenameContext,
    selections: &[BatchRenameSelection],
    template_source: &str,
    operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    let first = selections
        .first()
        .ok_or(RenameExecutionError::PreviewPlan(PlanError::EmptyBatch))?;
    let root_id = store.validate_source_query_rename_location(context, first.asset_id, first.location_id)?;
    prepare_batch_rename_scoped(
        store,
        root_id,
        selections,
        template_source,
        operation_id,
        created_at_ms,
        Some(context),
    )
}

fn prepare_batch_rename_scoped(
    store: &CatalogStore,
    root_id: Uuid,
    selections: &[BatchRenameSelection],
    template_source: &str,
    operation_id: Uuid,
    created_at_ms: i64,
    query: Option<SourceQueryRenameContext>,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    if root_id.is_nil()
        || operation_id.is_nil()
        || selections
            .iter()
            .any(|selection| selection.asset_id.is_nil() || selection.location_id.is_nil())
    {
        return Err(RenameExecutionError::InvalidSelectionIdentity);
    }
    if selections.is_empty() {
        return Err(RenameExecutionError::PreviewPlan(PlanError::EmptyBatch));
    }
    if selections.len() > MAX_RENAME_BATCH_ENTRIES {
        return Err(RenameExecutionError::PreviewPlan(PlanError::BatchTooLarge));
    }
    let template = parse_template(template_source).map_err(RenameExecutionError::PreviewTemplate)?;
    let mut candidates = Vec::with_capacity(selections.len());
    let mut source_parents = BTreeSet::new();
    let mut physical_sources = HashSet::new();
    let mut roots = std::collections::HashMap::new();

    for (index, selection) in selections.iter().copied().enumerate() {
        let resolved = store.resolve_native_location(selection.asset_id, selection.location_id)?;
        if let Some(context) = query {
            store.validate_source_query_rename_location(
                context,
                selection.asset_id,
                selection.location_id,
            )?;
        } else if resolved.root_id != root_id {
            return Err(RenameExecutionError::InvalidSelectionIdentity);
        }
        let source_path =
            NativePathKey::from_absolute_path(&resolved.path).map_err(RenameExecutionError::PreviewPath)?;
        let fingerprint =
            fingerprint_regular_file(&source_path).map_err(RenameExecutionError::PreviewPreflight)?;
        let Some(expected_file_id) = resolved.expected_file_id_key.as_ref() else {
            return Err(RenameExecutionError::SourceIdentityUnavailable);
        };
        if fingerprint.file_id() != expected_file_id
            || fingerprint.byte_size() != resolved.expected_byte_size
            || timestamp_to_milliseconds(fingerprint.modified_at()) != Some(resolved.expected_modified_at_ms)
        {
            return Err(RenameExecutionError::SourceChanged);
        }
        if query.is_some() && !physical_sources.insert(source_path.clone()) {
            continue;
        }
        roots.insert(selection.location_id, resolved.root_id);
        let parent = resolved
            .path
            .parent()
            .ok_or(RenameExecutionError::InvalidSelectionIdentity)?;
        source_parents.insert(parent.to_path_buf());
        let file_name = resolved
            .path
            .file_name()
            .ok_or(RenameExecutionError::InvalidSelectionIdentity)?;
        let stable_order =
            u64::try_from(index).map_err(|_| RenameExecutionError::InvalidSelectionIdentity)?;
        candidates.push(RenameCandidate::new(
            selection.asset_id,
            selection.location_id,
            source_path,
            fingerprint,
            stable_order,
            RenameValues {
                original_stem: Path::new(file_name)
                    .file_stem()
                    .map_or_else(OsString::new, OsString::from),
                extension: Path::new(file_name).extension().map(OsString::from),
                folder: parent.file_name().map(OsString::from),
                sequence: 0,
                date: None,
                dimensions: resolved
                    .width
                    .zip(resolved.height)
                    .and_then(|(width, height)| PixelDimensions::new(width, height)),
                exif: VariableMap::new(),
                metadata: VariableMap::new(),
            },
        ));
    }

    let occupied_paths = snapshot_occupied_paths(&source_parents)?;
    let plan = plan_renames(
        &template,
        RenameSnapshot::new(candidates, occupied_paths),
        PlanOptions {
            max_entries: MAX_RENAME_BATCH_ENTRIES,
            missing_value_policy: MissingValuePolicy::Error,
            ..PlanOptions::default()
        },
    )
    .map_err(RenameExecutionError::PreviewPlan)?;
    let entries = plan
        .entries()
        .iter()
        .map(|entry| {
            Ok(BatchRenamePreviewEntry {
                asset_id: entry.asset_id(),
                location_id: entry.location_id(),
                source_name: display_leaf(entry.source_path())?,
                target_name: display_leaf(entry.target_path())?,
            })
        })
        .collect::<Result<Vec<_>, RenameExecutionError>>()?;
    let preflight = preflight_rename(&plan).map_err(RenameExecutionError::PreviewPreflight)?;
    let mut operation = preflight
        .prepare_operation(operation_id, root_id, created_at_ms, &plan)
        .map_err(RenameExecutionError::PreviewPreflight)?;
    if let Some(context) = query {
        let bindings = operation
            .entries()
            .iter()
            .map(|entry| RenameEntryRoot {
                location_id: entry.location_id(),
                root_id: roots[&entry.location_id()],
            })
            .collect();
        operation = operation.with_source_query(context, bindings).map_err(|error| {
            RenameExecutionError::PreviewPreflight(NativeRenamePreflightError::Journal(error))
        })?;
    }
    Ok(PreparedBatchRename {
        operation,
        entries: entries.into_boxed_slice(),
    })
}

fn snapshot_occupied_paths(
    source_parents: &BTreeSet<std::path::PathBuf>,
) -> Result<BTreeSet<NativePathKey>, RenameExecutionError> {
    let mut occupied = BTreeSet::new();
    for parent in source_parents {
        let mut count = 0_usize;
        for entry in fs::read_dir(parent).map_err(RenameExecutionError::PreviewIo)? {
            let entry = entry.map_err(RenameExecutionError::PreviewIo)?;
            count = count.saturating_add(1);
            if count > MAX_PREFLIGHT_DIRECTORY_ENTRIES {
                return Err(RenameExecutionError::PreviewDirectoryTooLarge);
            }
            occupied.insert(
                NativePathKey::from_absolute_path(&entry.path())
                    .map_err(RenameExecutionError::PreviewPath)?,
            );
        }
    }
    Ok(occupied)
}

fn display_leaf(path: &NativePathKey) -> Result<String, RenameExecutionError> {
    let decoded = path.to_path_buf().map_err(RenameExecutionError::PreviewPath)?;
    decoded
        .file_name()
        .map(|name| {
            name.to_string_lossy()
                .chars()
                .map(|character| {
                    if character.is_control() || is_bidi_control(character) {
                        '\u{fffd}'
                    } else {
                        character
                    }
                })
                .collect()
        })
        .ok_or(RenameExecutionError::InvalidSelectionIdentity)
}

const fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn timestamp_to_milliseconds(timestamp: atlas_rename_core::NativeTimestamp) -> Option<i64> {
    timestamp
        .seconds()
        .checked_mul(1_000)
        .and_then(|milliseconds| milliseconds.checked_add(i64::from(timestamp.nanoseconds() / 1_000_000)))
}

/// Constructs a new, exact inverse operation from one completed rename.
///
/// This function reads private terminal evidence, reverses source and target paths, then runs the
/// ordinary bounded native collision preflight. Every current destination fingerprint and every
/// former-source target is checked before a journal row or filesystem entry is mutated.
///
/// # Errors
///
/// Returns [`RenameExecutionError::OperationNotFound`] when the source operation is not completed,
/// [`RenameExecutionError::UndoPreflight`] when a file changed or a target became occupied, and a
/// redacted planning/catalogue error for malformed durable evidence.
pub fn prepare_rename_undo(
    store: &mut CatalogStore,
    completed_operation_id: Uuid,
    undo_operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedRenameOperation, RenameExecutionError> {
    prepare_rename_undo_preview_inner(
        store,
        None,
        completed_operation_id,
        undo_operation_id,
        created_at_ms,
    )
    .map(PreparedBatchRename::into_operation)
}

/// Constructs a redacted, exact inverse preview from one completed rename.
///
/// The expected root is checked against private completed journal evidence before any native
/// preflight. Only display leaves, stable asset/location identifiers and confirmation hashes are
/// exposed through [`PreparedBatchRename`]; preparing the preview does not insert a journal row or
/// mutate the filesystem.
///
/// # Errors
///
/// Returns [`RenameExecutionError::InvalidSelectionIdentity`] when the completed operation does
/// not belong to `expected_root_id`, and the same fail-closed Undo errors as
/// [`prepare_rename_undo`] for unavailable or contradictory evidence.
pub fn prepare_batch_rename_undo(
    store: &mut CatalogStore,
    expected_root_id: Uuid,
    completed_operation_id: Uuid,
    undo_operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    if expected_root_id.is_nil() {
        return Err(RenameExecutionError::InvalidSelectionIdentity);
    }
    prepare_rename_undo_preview_inner(
        store,
        Some(RenameOwner::Root(expected_root_id)),
        completed_operation_id,
        undo_operation_id,
        created_at_ms,
    )
}

/// Prepares the exact inverse of one completed aggregate operation in the same query scope.
///
/// # Errors
/// Rejects another owner, stale query revision or contradictory filesystem evidence.
pub fn prepare_source_query_batch_rename_undo(
    store: &mut CatalogStore,
    context: SourceQueryRenameContext,
    completed_operation_id: Uuid,
    undo_operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    prepare_rename_undo_preview_inner(
        store,
        Some(RenameOwner::SourceQuery(context)),
        completed_operation_id,
        undo_operation_id,
        created_at_ms,
    )
}

fn prepare_rename_undo_preview_inner(
    store: &mut CatalogStore,
    expected_owner: Option<RenameOwner>,
    completed_operation_id: Uuid,
    undo_operation_id: Uuid,
    created_at_ms: i64,
) -> Result<PreparedBatchRename, RenameExecutionError> {
    if completed_operation_id == undo_operation_id || undo_operation_id.is_nil() {
        return Err(RenameExecutionError::InvalidUndoOperationIdentity);
    }
    let completed = store
        .completed_rename_operation_evidence(completed_operation_id)?
        .ok_or(RenameExecutionError::OperationNotFound)?;
    if expected_owner.is_some_and(|expected| match (expected, completed.owner) {
        (RenameOwner::Root(a), RenameOwner::Root(b)) => a != b,
        (RenameOwner::SourceQuery(a), RenameOwner::SourceQuery(b)) => a.query_id != b.query_id,
        _ => true,
    }) {
        return Err(RenameExecutionError::InvalidSelectionIdentity);
    }
    let query_context = if let RenameOwner::SourceQuery(previous) = completed.owner {
        let query = store.source_query(previous.query_id)?;
        let context = match expected_owner {
            Some(RenameOwner::SourceQuery(context)) => context,
            _ => SourceQueryRenameContext {
                query_id: previous.query_id,
                expected_revision: query.revision,
            },
        };
        if context.expected_revision != query.revision {
            return Err(CatalogError::SourceQueryRevisionConflict {
                query_id: query.query_id,
                expected: context.expected_revision,
                actual: query.revision,
            }
            .into());
        }
        Some(context)
    } else {
        None
    };
    let roots = completed
        .entries
        .iter()
        .map(|entry| RenameEntryRoot {
            location_id: entry.location_id,
            root_id: entry.root_id,
        })
        .collect();
    let root_id = completed.root_id;
    let mut candidates = Vec::with_capacity(completed.entries.len());
    for entry in completed.entries {
        let fingerprint = entry
            .post_fingerprint
            .ok_or(RenameExecutionError::InvalidUndoEvidence)?;
        candidates.push(UndoRenameCandidate::new(
            entry.asset_id,
            entry.location_id,
            entry.target_path,
            entry.source_path,
            fingerprint,
            u64::try_from(entry.entry_index).map_err(|_| RenameExecutionError::InvalidUndoEvidence)?,
        ));
    }
    let plan =
        plan_undo_rename(candidates, MAX_RENAME_BATCH_ENTRIES).map_err(RenameExecutionError::UndoPlan)?;
    let entries = plan
        .entries()
        .iter()
        .map(|entry| {
            Ok(BatchRenamePreviewEntry {
                asset_id: entry.asset_id(),
                location_id: entry.location_id(),
                source_name: display_leaf(entry.source_path())?,
                target_name: display_leaf(entry.target_path())?,
            })
        })
        .collect::<Result<Vec<_>, RenameExecutionError>>()?;
    let mut operation = preflight_rename(&plan)
        .map_err(RenameExecutionError::UndoPreflight)?
        .prepare_operation(undo_operation_id, root_id, created_at_ms, &plan)
        .map_err(RenameExecutionError::UndoPreflight)?
        .with_undo_parent(completed_operation_id)
        .map_err(|error| RenameExecutionError::UndoPreflight(NativeRenamePreflightError::Journal(error)))?;
    if let Some(context) = query_context {
        operation = operation.with_source_query(context, roots).map_err(|error| {
            RenameExecutionError::UndoPreflight(NativeRenamePreflightError::Journal(error))
        })?;
    }
    Ok(PreparedBatchRename {
        operation,
        entries: entries.into_boxed_slice(),
    })
}

/// Executes Undo as a new journaled, no-clobber forward rename.
///
/// A successful result is independently recoverable through [`recover_forward_rename`] using the
/// new operation ID. The completed source operation remains immutable audit evidence.
///
/// # Errors
///
/// Returns before any mutation when inverse preparation fails, or leaves the new operation at its
/// last recoverable boundary when ordinary forward execution fails.
pub fn execute_rename_undo(
    store: &mut CatalogStore,
    completed_operation_id: Uuid,
    undo_operation_id: Uuid,
    created_at_ms: i64,
    clock: &mut impl JournalClock,
) -> Result<RenamePublicationReceipt, RenameExecutionError> {
    let operation = prepare_rename_undo(store, completed_operation_id, undo_operation_id, created_at_ms)?;
    execute_prepared_rename(store, &operation, clock)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MutationPhase {
    Stage,
    Publish,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExecutionBoundary {
    BeforePrepare,
    AfterPrepare,
    BeforeOperationCheckpoint(RenameOperationState),
    AfterOperationCheckpoint(RenameOperationState),
    BeforeMutation {
        phase: MutationPhase,
        entry_index: usize,
    },
    AfterMutation {
        phase: MutationPhase,
        entry_index: usize,
    },
    BeforeEntryCheckpoint {
        state: RenameEntryState,
        entry_index: usize,
    },
    AfterEntryCheckpoint {
        state: RenameEntryState,
        entry_index: usize,
    },
    BeforeCatalogCommit,
    AfterCatalogCommit,
}

trait ExecutionHook {
    fn reach(&mut self, boundary: ExecutionBoundary) -> Result<(), RenameExecutionError>;
}

struct NoopExecutionHook;

impl ExecutionHook for NoopExecutionHook {
    fn reach(&mut self, _boundary: ExecutionBoundary) -> Result<(), RenameExecutionError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RollbackMutationPhase {
    Restage,
    Restore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RollbackBoundary {
    BeforeOperationCheckpoint(RenameOperationState),
    AfterOperationCheckpoint(RenameOperationState),
    BeforeMutation {
        phase: RollbackMutationPhase,
        entry_index: usize,
    },
    AfterMutation {
        phase: RollbackMutationPhase,
        entry_index: usize,
    },
    BeforeEntryCheckpoint {
        state: RenameEntryState,
        entry_index: usize,
    },
    AfterEntryCheckpoint {
        state: RenameEntryState,
        entry_index: usize,
    },
}

trait RollbackHook {
    fn reach(&mut self, boundary: RollbackBoundary) -> Result<(), RenameExecutionError>;
}

struct NoopRollbackHook;

impl RollbackHook for NoopRollbackHook {
    fn reach(&mut self, _boundary: RollbackBoundary) -> Result<(), RenameExecutionError> {
        Ok(())
    }
}

/// Inserts an immutable operation, stages every source, publishes in dependency-safe order, and
/// checkpoints each successful filesystem mutation, then commits catalogue/FTS state atomically.
///
/// This is a deliberately durable saga rather than a fictional cross-filesystem/SQLite
/// transaction. A syscall may succeed immediately before its checkpoint fails; the journal then
/// remains behind the filesystem and the recovery phase must reconcile exact fingerprints. This
/// function never retries or guesses in that state.
///
/// # Errors
///
/// Returns immediately after the first clock, catalogue, staging, publication, or catalogue-commit
/// failure. The
/// journal and filesystem are left at their last durable/native boundary for recovery; no target is
/// overwritten and no compensating rename is attempted implicitly.
pub fn execute_prepared_rename(
    store: &mut CatalogStore,
    operation: &PreparedRenameOperation,
    clock: &mut impl JournalClock,
) -> Result<RenamePublicationReceipt, RenameExecutionError> {
    execute_prepared_rename_with_hook(store, operation, clock, &mut NoopExecutionHook)
}

fn execute_prepared_rename_with_hook(
    store: &mut CatalogStore,
    operation: &PreparedRenameOperation,
    clock: &mut impl JournalClock,
    hook: &mut impl ExecutionHook,
) -> Result<RenamePublicationReceipt, RenameExecutionError> {
    validate_unmutated_operation(operation)?;
    hook.reach(ExecutionBoundary::BeforePrepare)?;
    store.prepare_rename_operation(operation)?;
    hook.reach(ExecutionBoundary::AfterPrepare)?;
    store.validate_rename_operation_roots(operation.operation_id())?;
    let mut timestamp = MonotonicTimestamp::new(operation.created_at_ms());
    let operation_id = operation.operation_id();
    hook.reach(ExecutionBoundary::BeforeOperationCheckpoint(
        RenameOperationState::Staging,
    ))?;
    let mut revision = store.transition_rename_operation(
        operation_id,
        0,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        timestamp.next(clock)?,
        None,
    )?;
    hook.reach(ExecutionBoundary::AfterOperationCheckpoint(
        RenameOperationState::Staging,
    ))?;

    for (entry_index, entry) in operation.entries().iter().enumerate() {
        hook.reach(ExecutionBoundary::BeforeMutation {
            phase: MutationPhase::Stage,
            entry_index,
        })?;
        stage_rename_entry(entry).map_err(|source| RenameExecutionError::Stage { entry_index, source })?;
        hook.reach(ExecutionBoundary::AfterMutation {
            phase: MutationPhase::Stage,
            entry_index,
        })?;
        hook.reach(ExecutionBoundary::BeforeEntryCheckpoint {
            state: RenameEntryState::Staged,
            entry_index,
        })?;
        revision = store.checkpoint_rename_entry(
            operation_id,
            entry_index,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            timestamp.next(clock)?,
            None,
            None,
        )?;
        hook.reach(ExecutionBoundary::AfterEntryCheckpoint {
            state: RenameEntryState::Staged,
            entry_index,
        })?;
    }

    hook.reach(ExecutionBoundary::BeforeOperationCheckpoint(
        RenameOperationState::Publishing,
    ))?;
    revision = store.transition_rename_operation(
        operation_id,
        revision,
        RenameOperationState::Staging,
        RenameOperationState::Publishing,
        timestamp.next(clock)?,
        None,
    )?;
    hook.reach(ExecutionBoundary::AfterOperationCheckpoint(
        RenameOperationState::Publishing,
    ))?;

    let mut publication_order = operation.entries().iter().enumerate().collect::<Vec<_>>();
    publication_order.sort_by_key(|(_, entry)| entry.publish_order());
    for (entry_index, entry) in publication_order {
        hook.reach(ExecutionBoundary::BeforeMutation {
            phase: MutationPhase::Publish,
            entry_index,
        })?;
        let post_fingerprint = publish_rename_entry(entry)
            .map_err(|source| RenameExecutionError::Publish { entry_index, source })?;
        hook.reach(ExecutionBoundary::AfterMutation {
            phase: MutationPhase::Publish,
            entry_index,
        })?;
        hook.reach(ExecutionBoundary::BeforeEntryCheckpoint {
            state: RenameEntryState::Published,
            entry_index,
        })?;
        revision = store.checkpoint_rename_entry(
            operation_id,
            entry_index,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            timestamp.next(clock)?,
            Some(&post_fingerprint),
            None,
        )?;
        hook.reach(ExecutionBoundary::AfterEntryCheckpoint {
            state: RenameEntryState::Published,
            entry_index,
        })?;
    }

    hook.reach(ExecutionBoundary::BeforeOperationCheckpoint(
        RenameOperationState::CatalogPending,
    ))?;
    revision = store.transition_rename_operation(
        operation_id,
        revision,
        RenameOperationState::Publishing,
        RenameOperationState::CatalogPending,
        timestamp.next(clock)?,
        None,
    )?;
    hook.reach(ExecutionBoundary::AfterOperationCheckpoint(
        RenameOperationState::CatalogPending,
    ))?;
    hook.reach(ExecutionBoundary::BeforeCatalogCommit)?;
    revision = store.commit_published_rename(operation_id, revision, timestamp.next(clock)?)?;
    hook.reach(ExecutionBoundary::AfterCatalogCommit)?;
    Ok(RenamePublicationReceipt {
        operation_id,
        revision,
        state: RenameOperationState::Completed,
        published_entries: operation.entries().len(),
    })
}

fn validate_unmutated_operation(operation: &PreparedRenameOperation) -> Result<(), RenameExecutionError> {
    for (entry_index, entry) in operation.entries().iter().enumerate() {
        let source = inspect_recovery_path(entry_index, entry.source_path(), entry.source_fingerprint())?;
        let staging = inspect_recovery_path(entry_index, entry.staging_path(), entry.source_fingerprint())?;
        if source != RenamePathState::Expected || staging != RenamePathState::Missing {
            return Err(RenameExecutionError::ExecutionPreviewStale);
        }
    }
    Ok(())
}

/// Cancels an unmutated operation or restores every pre-catalogue filesystem entry to its exact
/// original source name.
///
/// Rollback is a durable two-phase saga. Published entries are first moved back to their private
/// staging names; only after every mutated entry is staged are sources restored. This makes chains,
/// swaps and cycles reversible without overwriting another entry. Every native move is fenced by
/// the immutable source fingerprint and checkpointed before the next phase. Calling the function
/// again after a lost response returns the same terminal outcome.
///
/// A completed catalogue commit is deliberately outside this API: callers must create a verified
/// Undo operation instead.
///
/// # Errors
///
/// Returns [`RenameExecutionError::OperationNotFound`] for an unknown operation,
/// [`RenameExecutionError::RollbackRequiresUndo`] for a completed operation, or a redacted
/// catalogue/native error. Contradictory evidence is fenced into `needs_attention` and returned as
/// [`RenameExecutionError::RollbackConflict`].
pub fn rollback_forward_rename(
    store: &mut CatalogStore,
    operation_id: Uuid,
    clock: &mut impl JournalClock,
) -> Result<RenameRollbackReceipt, RenameExecutionError> {
    rollback_forward_rename_with_hook(store, operation_id, clock, &mut NoopRollbackHook)
}

fn rollback_forward_rename_with_hook(
    store: &mut CatalogStore,
    operation_id: Uuid,
    clock: &mut impl JournalClock,
    hook: &mut impl RollbackHook,
) -> Result<RenameRollbackReceipt, RenameExecutionError> {
    let unresolved = store.load_unresolved_rename_operations()?;
    let Some(mut operation) = unresolved
        .into_iter()
        .find(|operation| operation.operation_id == operation_id)
    else {
        let terminal = store
            .terminal_rename_operation(operation_id)?
            .ok_or(RenameExecutionError::OperationNotFound)?;
        return match terminal.state {
            RenameOperationState::Completed => Err(RenameExecutionError::RollbackRequiresUndo),
            RenameOperationState::Cancelled | RenameOperationState::RolledBack => Ok(RenameRollbackReceipt {
                operation_id,
                revision: terminal.revision,
                state: terminal.state,
                closed_entries: terminal.entry_count,
            }),
            _ => Err(RenameExecutionError::OperationNotFound),
        };
    };
    let mut timestamp = MonotonicTimestamp::new(operation.updated_at_ms);

    if operation.state == RenameOperationState::Prepared {
        hook.reach(RollbackBoundary::BeforeOperationCheckpoint(
            RenameOperationState::Cancelled,
        ))?;
        operation.revision = store.transition_rename_operation(
            operation.operation_id,
            operation.revision,
            RenameOperationState::Prepared,
            RenameOperationState::Cancelled,
            timestamp.next(clock)?,
            None,
        )?;
        hook.reach(RollbackBoundary::AfterOperationCheckpoint(
            RenameOperationState::Cancelled,
        ))?;
        return Ok(RenameRollbackReceipt {
            operation_id,
            revision: operation.revision,
            state: RenameOperationState::Cancelled,
            closed_entries: operation.entries.len(),
        });
    }

    if operation.state == RenameOperationState::Staging {
        reconcile_staging_before_rollback(store, &mut operation, &mut timestamp, clock, hook)?;
    }
    if operation.state != RenameOperationState::RollingBack {
        if !matches!(
            operation.state,
            RenameOperationState::Staging
                | RenameOperationState::Publishing
                | RenameOperationState::CatalogPending
                | RenameOperationState::NeedsAttention
        ) {
            return Err(RenameExecutionError::RollbackConflict);
        }
        let expected_state = operation.state;
        hook.reach(RollbackBoundary::BeforeOperationCheckpoint(
            RenameOperationState::RollingBack,
        ))?;
        operation.revision = store.transition_rename_operation(
            operation.operation_id,
            operation.revision,
            expected_state,
            RenameOperationState::RollingBack,
            timestamp.next(clock)?,
            None,
        )?;
        operation.state = RenameOperationState::RollingBack;
        hook.reach(RollbackBoundary::AfterOperationCheckpoint(
            RenameOperationState::RollingBack,
        ))?;
    }

    move_rollback_entries_to_staging(store, &mut operation, &mut timestamp, clock, hook)?;
    restore_rollback_sources(store, &mut operation, &mut timestamp, clock, hook)?;
    hook.reach(RollbackBoundary::BeforeOperationCheckpoint(
        RenameOperationState::RolledBack,
    ))?;
    operation.revision = store.transition_rename_operation(
        operation.operation_id,
        operation.revision,
        RenameOperationState::RollingBack,
        RenameOperationState::RolledBack,
        timestamp.next(clock)?,
        None,
    )?;
    operation.state = RenameOperationState::RolledBack;
    hook.reach(RollbackBoundary::AfterOperationCheckpoint(
        RenameOperationState::RolledBack,
    ))?;
    Ok(RenameRollbackReceipt {
        operation_id,
        revision: operation.revision,
        state: RenameOperationState::RolledBack,
        closed_entries: operation.entries.len(),
    })
}

fn reconcile_staging_before_rollback(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
    hook: &mut impl RollbackHook,
) -> Result<(), RenameExecutionError> {
    for entry_index in 0..operation.entries.len() {
        let state = operation.entries[entry_index].state;
        let source = inspect_recovery_path(
            entry_index,
            &operation.entries[entry_index].source_path,
            &operation.entries[entry_index].source_fingerprint,
        )?;
        let staging = inspect_recovery_path(
            entry_index,
            &operation.entries[entry_index].staging_path,
            &operation.entries[entry_index].source_fingerprint,
        )?;
        match (state, source, staging) {
            (RenameEntryState::Planned, RenamePathState::Expected, RenamePathState::Missing)
            | (RenameEntryState::Staged, _, RenamePathState::Expected) => {}
            (RenameEntryState::Planned, RenamePathState::Missing, RenamePathState::Expected) => {
                hook.reach(RollbackBoundary::BeforeEntryCheckpoint {
                    state: RenameEntryState::Staged,
                    entry_index,
                })?;
                operation.revision = store.checkpoint_rename_entry(
                    operation.operation_id,
                    entry_index,
                    operation.revision,
                    RenameOperationState::Staging,
                    RenameEntryState::Planned,
                    RenameEntryState::Staged,
                    timestamp.next(clock)?,
                    None,
                    None,
                )?;
                operation.entries[entry_index].state = RenameEntryState::Staged;
                hook.reach(RollbackBoundary::AfterEntryCheckpoint {
                    state: RenameEntryState::Staged,
                    entry_index,
                })?;
            }
            _ => return fence_rollback_conflict(store, operation, timestamp, clock),
        }
    }
    Ok(())
}

fn move_rollback_entries_to_staging(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
    hook: &mut impl RollbackHook,
) -> Result<(), RenameExecutionError> {
    for entry_index in 0..operation.entries.len() {
        let state = operation.entries[entry_index].state;
        match state {
            RenameEntryState::Planned => {
                let source = inspect_recovery_path(
                    entry_index,
                    &operation.entries[entry_index].source_path,
                    &operation.entries[entry_index].source_fingerprint,
                )?;
                let staging = inspect_recovery_path(
                    entry_index,
                    &operation.entries[entry_index].staging_path,
                    &operation.entries[entry_index].source_fingerprint,
                )?;
                if source != RenamePathState::Expected || staging != RenamePathState::Missing {
                    return fence_rollback_conflict(store, operation, timestamp, clock);
                }
                checkpoint_rollback_entry(
                    store,
                    operation,
                    timestamp,
                    clock,
                    hook,
                    entry_index,
                    RenameEntryState::Planned,
                    RenameEntryState::Cancelled,
                )?;
            }
            RenameEntryState::Staged | RenameEntryState::Published | RenameEntryState::NeedsAttention => {
                let entry = prepared_entry_from_record(&operation.entries[entry_index]);
                let staging =
                    inspect_recovery_path(entry_index, entry.staging_path(), entry.source_fingerprint())?;
                let target =
                    inspect_recovery_path(entry_index, entry.target_path(), entry.source_fingerprint())?;
                match (staging, target) {
                    (RenamePathState::Expected, RenamePathState::Expected) => {
                        return fence_rollback_conflict(store, operation, timestamp, clock);
                    }
                    (RenamePathState::Expected, _) => {}
                    (RenamePathState::Missing, RenamePathState::Expected) => {
                        hook.reach(RollbackBoundary::BeforeMutation {
                            phase: RollbackMutationPhase::Restage,
                            entry_index,
                        })?;
                        restage_published_rename_entry(&entry).map_err(|source| {
                            RenameExecutionError::RollbackRestage { entry_index, source }
                        })?;
                        hook.reach(RollbackBoundary::AfterMutation {
                            phase: RollbackMutationPhase::Restage,
                            entry_index,
                        })?;
                    }
                    _ => return fence_rollback_conflict(store, operation, timestamp, clock),
                }
                checkpoint_rollback_entry(
                    store,
                    operation,
                    timestamp,
                    clock,
                    hook,
                    entry_index,
                    state,
                    RenameEntryState::RollingBack,
                )?;
            }
            RenameEntryState::RollingBack => {
                let staging = inspect_recovery_path(
                    entry_index,
                    &operation.entries[entry_index].staging_path,
                    &operation.entries[entry_index].source_fingerprint,
                )?;
                let source = inspect_recovery_path(
                    entry_index,
                    &operation.entries[entry_index].source_path,
                    &operation.entries[entry_index].source_fingerprint,
                )?;
                if !matches!(
                    (staging, source),
                    (RenamePathState::Expected, RenamePathState::Missing)
                        | (RenamePathState::Missing, RenamePathState::Expected)
                ) {
                    return fence_rollback_conflict(store, operation, timestamp, clock);
                }
            }
            RenameEntryState::Cancelled | RenameEntryState::RolledBack => {
                if inspect_recovery_path(
                    entry_index,
                    &operation.entries[entry_index].source_path,
                    &operation.entries[entry_index].source_fingerprint,
                )? != RenamePathState::Expected
                {
                    return fence_rollback_conflict(store, operation, timestamp, clock);
                }
            }
            RenameEntryState::Catalogued | RenameEntryState::Completed => {
                return fence_rollback_conflict(store, operation, timestamp, clock);
            }
        }
    }
    Ok(())
}

fn restore_rollback_sources(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
    hook: &mut impl RollbackHook,
) -> Result<(), RenameExecutionError> {
    for entry_index in 0..operation.entries.len() {
        if operation.entries[entry_index].state != RenameEntryState::RollingBack {
            continue;
        }
        let entry = prepared_entry_from_record(&operation.entries[entry_index]);
        let staging = inspect_recovery_path(entry_index, entry.staging_path(), entry.source_fingerprint())?;
        let source = inspect_recovery_path(entry_index, entry.source_path(), entry.source_fingerprint())?;
        match (staging, source) {
            (RenamePathState::Expected, RenamePathState::Missing) => {
                hook.reach(RollbackBoundary::BeforeMutation {
                    phase: RollbackMutationPhase::Restore,
                    entry_index,
                })?;
                restore_staged_rename_entry(&entry)
                    .map_err(|source| RenameExecutionError::RollbackRestore { entry_index, source })?;
                hook.reach(RollbackBoundary::AfterMutation {
                    phase: RollbackMutationPhase::Restore,
                    entry_index,
                })?;
            }
            (RenamePathState::Missing, RenamePathState::Expected) => {}
            _ => return fence_rollback_conflict(store, operation, timestamp, clock),
        }
        checkpoint_rollback_entry(
            store,
            operation,
            timestamp,
            clock,
            hook,
            entry_index,
            RenameEntryState::RollingBack,
            RenameEntryState::RolledBack,
        )?;
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "the rollback checkpoint fence is intentionally explicit"
)]
fn checkpoint_rollback_entry(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
    hook: &mut impl RollbackHook,
    entry_index: usize,
    expected_state: RenameEntryState,
    next_state: RenameEntryState,
) -> Result<(), RenameExecutionError> {
    hook.reach(RollbackBoundary::BeforeEntryCheckpoint {
        state: next_state,
        entry_index,
    })?;
    operation.revision = store.checkpoint_rename_entry(
        operation.operation_id,
        entry_index,
        operation.revision,
        RenameOperationState::RollingBack,
        expected_state,
        next_state,
        timestamp.next(clock)?,
        None,
        None,
    )?;
    operation.entries[entry_index].state = next_state;
    hook.reach(RollbackBoundary::AfterEntryCheckpoint {
        state: next_state,
        entry_index,
    })?;
    Ok(())
}

fn fence_rollback_conflict<T>(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<T, RenameExecutionError> {
    if operation.state != RenameOperationState::NeedsAttention {
        operation.revision = store.transition_rename_operation(
            operation.operation_id,
            operation.revision,
            operation.state,
            RenameOperationState::NeedsAttention,
            timestamp.next(clock)?,
            Some("rollback_conflict"),
        )?;
        operation.state = RenameOperationState::NeedsAttention;
    }
    Err(RenameExecutionError::RollbackConflict)
}

/// Resumes one non-terminal forward rename from exact journal and filesystem evidence.
///
/// Recovery is idempotent. A journal checkpoint that lags a successful native move is advanced only
/// when exactly one expected fingerprint proves that move. Contradictory or ambiguous evidence is
/// fenced into `needs_attention` (or cancelled before the first mutation) and is never guessed.
/// A catalogue transaction that committed immediately before a lost response is recognized from
/// redacted terminal evidence and returns the same receipt.
///
/// # Errors
///
/// Returns [`RenameExecutionError::OperationNotFound`] when neither unresolved nor completed
/// evidence exists,
/// [`RenameExecutionError::RecoveryConflict`] after fencing contradictory evidence, or a redacted
/// catalogue/native error when evidence cannot be read or a safe resumed mutation fails.
pub fn recover_forward_rename(
    store: &mut CatalogStore,
    operation_id: Uuid,
    clock: &mut impl JournalClock,
) -> Result<RenamePublicationReceipt, RenameExecutionError> {
    let unresolved = store.load_unresolved_rename_operations()?;
    let Some(operation) = unresolved
        .into_iter()
        .find(|operation| operation.operation_id == operation_id)
    else {
        return store
            .completed_rename_operation(operation_id)?
            .map(|completed| RenamePublicationReceipt {
                operation_id: completed.operation_id,
                revision: completed.revision,
                state: RenameOperationState::Completed,
                published_entries: completed.entry_count,
            })
            .ok_or(RenameExecutionError::OperationNotFound);
    };
    recover_unresolved_forward_rename(store, operation, clock)
}

/// Recovers every non-terminal forward rename before other desktop catalogue consumers start.
///
/// The unresolved journal is loaded once in its stable database order. Operations with
/// contradictory evidence are fenced and counted, while an infrastructure or observation error
/// aborts the pass so the application cannot expose a catalogue that may lag the filesystem.
/// Calling this function again is safe: completed and cancelled operations are terminal and no
/// longer appear in the unresolved set.
///
/// # Errors
///
/// Returns a redacted catalogue, clock, or native observation error when a safe decision could not
/// be made for every unresolved operation. A conflict that was durably fenced is reported in the
/// returned counts rather than as an error.
pub fn recover_all_forward_renames(
    store: &mut CatalogStore,
    clock: &mut impl JournalClock,
) -> Result<RenameStartupRecoveryReport, RenameExecutionError> {
    let unresolved = store.load_unresolved_rename_operations()?;
    let mut report = RenameStartupRecoveryReport::default();
    for operation in unresolved {
        let operation_id = operation.operation_id;
        if operation.state == RenameOperationState::RollingBack {
            match rollback_forward_rename(store, operation_id, clock) {
                Ok(receipt) if receipt.state == RenameOperationState::RolledBack => {
                    report.rolled_back += 1;
                }
                Ok(_) => report.cancelled += 1,
                Err(RenameExecutionError::RollbackConflict) => {
                    report.attention_required += 1;
                }
                Err(error) => return Err(error),
            }
            continue;
        }
        match recover_unresolved_forward_rename(store, operation, clock) {
            Ok(_) => report.recovered += 1,
            Err(RenameExecutionError::RecoveryConflict) => {
                let remains_unresolved = store
                    .load_unresolved_rename_operations()?
                    .into_iter()
                    .any(|operation| operation.operation_id == operation_id);
                if remains_unresolved {
                    report.attention_required += 1;
                } else {
                    report.cancelled += 1;
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(report)
}

fn recover_unresolved_forward_rename(
    store: &mut CatalogStore,
    mut operation: RenameJournalOperationRecord,
    clock: &mut impl JournalClock,
) -> Result<RenamePublicationReceipt, RenameExecutionError> {
    let mut timestamp = MonotonicTimestamp::new(operation.updated_at_ms);

    if operation.state == RenameOperationState::NeedsAttention
        || operation.state == RenameOperationState::RollingBack
    {
        return Err(RenameExecutionError::RecoveryConflict);
    }
    match store.validate_rename_operation_roots(operation.operation_id) {
        Ok(()) => {}
        Err(CatalogError::RenameSourceChanged { .. }) => {
            return fence_recovery_conflict(store, &operation, &mut timestamp, clock);
        }
        Err(error) => return Err(error.into()),
    }
    if operation.state == RenameOperationState::Prepared {
        recover_prepared_phase(store, &mut operation, &mut timestamp, clock)?;
    }
    if operation.state == RenameOperationState::Staging {
        recover_staging_phase(store, &mut operation, &mut timestamp, clock)?;
    }
    if operation.state == RenameOperationState::Publishing {
        recover_publishing_phase(store, &mut operation, &mut timestamp, clock)?;
    }
    verify_catalog_pending(store, &operation, &mut timestamp, clock)?;
    operation.revision =
        store.commit_published_rename(operation.operation_id, operation.revision, timestamp.next(clock)?)?;
    operation.state = RenameOperationState::Completed;
    Ok(RenamePublicationReceipt {
        operation_id: operation.operation_id,
        revision: operation.revision,
        state: RenameOperationState::Completed,
        published_entries: operation.entries.len(),
    })
}

fn recover_prepared_phase(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<(), RenameExecutionError> {
    for (entry_index, entry) in operation.entries.iter().enumerate() {
        let source = inspect_recovery_path(entry_index, &entry.source_path, &entry.source_fingerprint)?;
        let staging = inspect_recovery_path(entry_index, &entry.staging_path, &entry.source_fingerprint)?;
        if source != RenamePathState::Expected || staging != RenamePathState::Missing {
            return fence_recovery_conflict(store, operation, timestamp, clock);
        }
    }
    operation.revision = store.transition_rename_operation(
        operation.operation_id,
        operation.revision,
        RenameOperationState::Prepared,
        RenameOperationState::Staging,
        timestamp.next(clock)?,
        None,
    )?;
    operation.state = RenameOperationState::Staging;
    Ok(())
}

fn recover_staging_phase(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<(), RenameExecutionError> {
    for entry_index in 0..operation.entries.len() {
        let state = operation.entries[entry_index].state;
        if state == RenameEntryState::Staged {
            let staging = inspect_recovery_path(
                entry_index,
                &operation.entries[entry_index].staging_path,
                &operation.entries[entry_index].source_fingerprint,
            )?;
            if staging != RenamePathState::Expected {
                return fence_recovery_conflict(store, operation, timestamp, clock);
            }
            continue;
        }
        if state != RenameEntryState::Planned {
            return fence_recovery_conflict(store, operation, timestamp, clock);
        }
        let entry = prepared_entry_from_record(&operation.entries[entry_index]);
        let source = inspect_recovery_path(entry_index, entry.source_path(), entry.source_fingerprint())?;
        let staging = inspect_recovery_path(entry_index, entry.staging_path(), entry.source_fingerprint())?;
        match (source, staging) {
            (RenamePathState::Expected, RenamePathState::Missing) => {
                stage_rename_entry(&entry)
                    .map_err(|source| RenameExecutionError::Stage { entry_index, source })?;
            }
            (RenamePathState::Missing, RenamePathState::Expected) => {}
            _ => return fence_recovery_conflict(store, operation, timestamp, clock),
        }
        operation.revision = store.checkpoint_rename_entry(
            operation.operation_id,
            entry_index,
            operation.revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            timestamp.next(clock)?,
            None,
            None,
        )?;
        operation.entries[entry_index].state = RenameEntryState::Staged;
    }
    operation.revision = store.transition_rename_operation(
        operation.operation_id,
        operation.revision,
        RenameOperationState::Staging,
        RenameOperationState::Publishing,
        timestamp.next(clock)?,
        None,
    )?;
    operation.state = RenameOperationState::Publishing;
    Ok(())
}

fn recover_publishing_phase(
    store: &mut CatalogStore,
    operation: &mut RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<(), RenameExecutionError> {
    let mut publication_order = (0..operation.entries.len()).collect::<Vec<_>>();
    publication_order.sort_by_key(|index| operation.entries[*index].publish_order);
    for entry_index in publication_order {
        let state = operation.entries[entry_index].state;
        if state == RenameEntryState::Published {
            let target = inspect_recovery_path(
                entry_index,
                &operation.entries[entry_index].target_path,
                &operation.entries[entry_index].source_fingerprint,
            )?;
            if target != RenamePathState::Expected {
                return fence_recovery_conflict(store, operation, timestamp, clock);
            }
            continue;
        }
        if state != RenameEntryState::Staged {
            return fence_recovery_conflict(store, operation, timestamp, clock);
        }
        let entry = prepared_entry_from_record(&operation.entries[entry_index]);
        let staging = inspect_recovery_path(entry_index, entry.staging_path(), entry.source_fingerprint())?;
        let target = inspect_recovery_path(entry_index, entry.target_path(), entry.source_fingerprint())?;
        let post_fingerprint = match (staging, target) {
            (RenamePathState::Expected, RenamePathState::Missing) => publish_rename_entry(&entry)
                .map_err(|source| RenameExecutionError::Publish { entry_index, source })?,
            (RenamePathState::Missing, RenamePathState::Expected) => entry.source_fingerprint().clone(),
            _ => return fence_recovery_conflict(store, operation, timestamp, clock),
        };
        operation.revision = store.checkpoint_rename_entry(
            operation.operation_id,
            entry_index,
            operation.revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            timestamp.next(clock)?,
            Some(&post_fingerprint),
            None,
        )?;
        operation.entries[entry_index].state = RenameEntryState::Published;
        operation.entries[entry_index].post_fingerprint = Some(post_fingerprint);
    }
    operation.revision = store.transition_rename_operation(
        operation.operation_id,
        operation.revision,
        RenameOperationState::Publishing,
        RenameOperationState::CatalogPending,
        timestamp.next(clock)?,
        None,
    )?;
    operation.state = RenameOperationState::CatalogPending;
    Ok(())
}

fn verify_catalog_pending(
    store: &mut CatalogStore,
    operation: &RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<(), RenameExecutionError> {
    if operation.state != RenameOperationState::CatalogPending {
        return fence_recovery_conflict(store, operation, timestamp, clock);
    }
    for (entry_index, entry) in operation.entries.iter().enumerate() {
        if entry.state != RenameEntryState::Published
            || inspect_recovery_path(entry_index, &entry.target_path, &entry.source_fingerprint)?
                != RenamePathState::Expected
        {
            return fence_recovery_conflict(store, operation, timestamp, clock);
        }
    }
    Ok(())
}

fn prepared_entry_from_record(entry: &RenameJournalEntryRecord) -> PreparedRenameEntry {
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
}

fn inspect_recovery_path(
    entry_index: usize,
    path: &NativePathKey,
    expected: &RenameFingerprint,
) -> Result<RenamePathState, RenameExecutionError> {
    inspect_rename_path(path, expected)
        .map_err(|source| RenameExecutionError::Inspect { entry_index, source })
}

fn fence_recovery_conflict<T>(
    store: &mut CatalogStore,
    operation: &RenameJournalOperationRecord,
    timestamp: &mut MonotonicTimestamp,
    clock: &mut impl JournalClock,
) -> Result<T, RenameExecutionError> {
    if operation.state == RenameOperationState::NeedsAttention
        || operation.state == RenameOperationState::RollingBack
    {
        return Err(RenameExecutionError::RecoveryConflict);
    }
    let next_state = if operation.state == RenameOperationState::Prepared {
        RenameOperationState::Cancelled
    } else {
        RenameOperationState::NeedsAttention
    };
    store.transition_rename_operation(
        operation.operation_id,
        operation.revision,
        operation.state,
        next_state,
        timestamp.next(clock)?,
        Some("recovery_conflict"),
    )?;
    Err(RenameExecutionError::RecoveryConflict)
}

struct MonotonicTimestamp {
    last_ms: i64,
}

impl MonotonicTimestamp {
    const fn new(initial_ms: i64) -> Self {
        Self { last_ms: initial_ms }
    }

    fn next(&mut self, clock: &mut impl JournalClock) -> Result<i64, RenameExecutionError> {
        self.last_ms = self.last_ms.max(clock.now_ms()?);
        Ok(self.last_ms)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::Path;

    use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};
    use atlas_library_scanner::{ScanOptions, scan_root};
    use atlas_native_path_key::NativePathKey;
    use atlas_rename_core::{
        PreparedRenameEntry, PreparedRenameOperation, RenameEntryState, RenameOperationLineage,
        RenameOperationState, TransitionKind,
    };
    #[cfg(windows)]
    use atlas_rename_fs::NativeRenameMutationError;
    use atlas_rename_fs::fingerprint_regular_file;
    use image::{ImageBuffer, Rgba};

    use super::*;

    #[derive(Default)]
    struct FixedClock {
        value: i64,
    }

    impl JournalClock for FixedClock {
        fn now_ms(&mut self) -> Result<i64, RenameExecutionError> {
            self.value += 1;
            Ok(self.value)
        }
    }

    fn write_png(path: &Path, value: u8) -> Result<(), Box<dyn std::error::Error>> {
        ImageBuffer::from_pixel(2, 2, Rgba([value, value, value, u8::MAX])).save(path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn preview_leaf_display_neutralizes_controls_without_changing_native_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let key = NativePathKey::from_absolute_path(Path::new("/tmp/left\n\u{202e}right.png"))?;
        assert_eq!(display_leaf(&key)?, "left��right.png");
        assert_eq!(key.to_path_buf()?, Path::new("/tmp/left\n\u{202e}right.png"));
        Ok(())
    }

    fn journal_fixture(
        directory: &Path,
        sources_and_targets: &[(&str, &str)],
    ) -> Result<(CatalogStore, CatalogStoreConfig, PreparedRenameOperation), Box<dyn std::error::Error>> {
        for (index, (source, _)) in sources_and_targets.iter().enumerate() {
            write_png(
                &directory.join(source),
                u8::try_from((index % 251) + 1).map_err(|_| "fixture index overflow")?,
            )?;
        }
        let report = scan_root(directory, ScanOptions::default())?;
        let canonical_directory = fs::canonicalize(directory)?;
        let config = CatalogStoreConfig {
            database_path: directory.join(".iv-rename-runtime-test.sqlite"),
            enable_wal: false,
            enable_fts5: true,
        };
        let mut store = CatalogStore::open(&config)?;
        let summary = store.apply_scan_report(&report)?;
        let browse = store.list_browse_assets(summary.root_id, 0, sources_and_targets.len())?;

        let mut entries = Vec::with_capacity(sources_and_targets.len());
        for (entry_index, (source_name, target_name)) in sources_and_targets.iter().enumerate() {
            let source = canonical_directory.join(source_name);
            let record = browse
                .assets
                .iter()
                .find(|asset| asset.file_name == *source_name)
                .ok_or("catalogue source missing")?;
            let source_key = NativePathKey::from_absolute_path(&source)?;
            entries.push(PreparedRenameEntry::new(
                record.asset_id,
                record.location_key,
                source_key.clone(),
                NativePathKey::from_absolute_path(&canonical_directory.join(target_name))?,
                NativePathKey::from_absolute_path(
                    &canonical_directory.join(format!(".iv-stage-runtime-{entry_index:04}")),
                )?,
                fingerprint_regular_file(&source_key)?,
                TransitionKind::Rename,
                None,
                None,
                entry_index,
            ));
        }
        Ok((
            store,
            config,
            PreparedRenameOperation::new(
                Uuid::new_v4(),
                summary.root_id,
                [0x11; 32],
                [0x22; 32],
                0,
                entries,
            )?,
        ))
    }

    fn single_entry_operation_in_store(
        store: &mut CatalogStore,
        directory: &Path,
        source_name: &str,
        target_name: &str,
        created_at_ms: i64,
    ) -> Result<PreparedRenameOperation, Box<dyn std::error::Error>> {
        let report = scan_root(directory, ScanOptions::default())?;
        let summary = store.apply_scan_report(&report)?;
        let source = fs::canonicalize(directory)?.join(source_name);
        let source_key = NativePathKey::from_absolute_path(&source)?;
        let record = store
            .list_browse_assets(summary.root_id, 0, 10)?
            .assets
            .into_iter()
            .find(|asset| asset.file_name == source_name)
            .ok_or("catalogue source missing")?;
        PreparedRenameOperation::new(
            Uuid::new_v4(),
            summary.root_id,
            [0x31; 32],
            [0x32; 32],
            created_at_ms,
            vec![PreparedRenameEntry::new(
                record.asset_id,
                record.location_key,
                source_key.clone(),
                NativePathKey::from_absolute_path(&fs::canonicalize(directory)?.join(target_name))?,
                NativePathKey::from_absolute_path(
                    &fs::canonicalize(directory)?
                        .join(format!(".iv-stage-startup-{}", Uuid::new_v4().simple())),
                )?,
                fingerprint_regular_file(&source_key)?,
                TransitionKind::Rename,
                None,
                None,
                0,
            )],
        )
        .map_err(Into::into)
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn batch_preview_resolves_opaque_locations_and_executes_the_confirmed_plan()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        write_png(&directory.path().join("first.png"), 1)?;
        write_png(&directory.path().join("second.png"), 2)?;
        let report = scan_root(directory.path(), ScanOptions::default())?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let summary = store.apply_scan_report(&report)?;
        let browse = store.list_browse_assets(summary.root_id, 0, 10)?;
        let selections = browse
            .assets
            .iter()
            .map(|asset| BatchRenameSelection {
                asset_id: asset.asset_id,
                location_id: asset.location_key,
            })
            .collect::<Vec<_>>();

        let template = ["photo-", "{seq:00}", ".", "{ext}"].concat();
        let preview = prepare_batch_rename(
            &store,
            summary.root_id,
            &selections,
            &template,
            Uuid::new_v4(),
            10,
        )?;

        assert_eq!(preview.entries().len(), 2);
        assert_eq!(preview.entries()[0].source_name, "first.png");
        assert_eq!(preview.entries()[0].target_name, "photo-01.png");
        assert_eq!(preview.entries()[1].source_name, "second.png");
        assert_eq!(preview.entries()[1].target_name, "photo-02.png");
        let operation_id = preview.operation_id();
        let receipt = execute_prepared_rename(
            &mut store,
            &preview.into_operation(),
            &mut FixedClock { value: 10 },
        )?;
        assert_eq!(receipt.operation_id, operation_id);
        assert!(directory.path().join("photo-01.png").exists());
        assert!(directory.path().join("photo-02.png").exists());
        assert!(!directory.path().join("first.png").exists());
        assert!(!directory.path().join("second.png").exists());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rename_updates_overlapping_source_aliases_before_a_watcher_rescan()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_catalog_store::{BrowseClassificationFilter, BrowseSort};
        let directory = tempfile::tempdir()?;
        let parent = directory.path().join("parent");
        let child = parent.join("child");
        let copy = directory.path().join("copy");
        fs::create_dir_all(&child)?;
        fs::create_dir(&copy)?;
        write_png(&child.join("before.png"), 1)?;
        fs::copy(child.join("before.png"), copy.join("copy.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let parent_root = store
            .apply_scan_report(&scan_root(
                &parent,
                ScanOptions {
                    recursive: true,
                    ..ScanOptions::default()
                },
            )?)?
            .root_id;
        let child_root = store
            .apply_scan_report(&scan_root(&child, ScanOptions::default())?)?
            .root_id;
        let copy_root = store
            .apply_scan_report(&scan_root(&copy, ScanOptions::default())?)?
            .root_id;
        store.choose_sources(
            &[
                (parent_root, "Parent".into()),
                (child_root, "Child".into()),
                (copy_root, "Copy".into()),
            ],
            1,
        )?;
        let query = store.create_source_query(&[parent_root, child_root, copy_root], 1)?;
        let filter = BrowseClassificationFilter::default();
        let sort = BrowseSort::default();
        let before = store.source_query_page(query.query_id, query.revision, &filter, sort, 0, 20)?;
        assert_eq!(before.total, 2);
        let old_alias = store.list_browse_assets(parent_root, 0, 10)?.assets[0].clone();
        let selected = store.list_browse_assets(child_root, 0, 10)?.assets[0].clone();
        store.update_asset_classification(old_alias.asset_id, 4, false, None, 2)?;
        store.update_asset_classification(selected.asset_id, 5, true, Some("yellow"), 2)?;
        let preview = prepare_batch_rename(
            &store,
            child_root,
            &[BatchRenameSelection {
                asset_id: selected.asset_id,
                location_id: selected.location_key,
            }],
            "after.{ext}",
            Uuid::new_v4(),
            10,
        )?;
        let operation = preview.into_operation();
        execute_prepared_rename(&mut store, &operation, &mut FixedClock { value: 10 })?;
        let alias = store.resolve_native_location(old_alias.asset_id, old_alias.location_key)?;
        assert_eq!(alias.path, child.join("after.png").canonicalize()?);
        let current = store.source_query(query.query_id)?;
        let after = store.source_query_page(query.query_id, current.revision, &filter, sort, 0, 20)?;
        assert_eq!(after.total, 2);
        assert_eq!(
            after
                .items
                .iter()
                .map(|item| item.item_id)
                .collect::<BTreeSet<_>>(),
            before.items.iter().map(|item| item.item_id).collect()
        );
        assert!(copy.join("copy.png").exists());
        let undo = prepare_batch_rename_undo(
            &mut store,
            child_root,
            operation.operation_id(),
            Uuid::new_v4(),
            100,
        )?;
        execute_prepared_rename(&mut store, &undo.into_operation(), &mut FixedClock { value: 100 })?;
        assert_eq!(
            store
                .resolve_native_location(old_alias.asset_id, old_alias.location_key)?
                .path,
            child.join("before.png").canonicalize()?
        );
        assert_eq!(store.list_browse_assets(parent_root, 0, 10)?.assets[0].rating, 4);
        assert_eq!(store.list_browse_assets(child_root, 0, 10)?.assets[0].rating, 5);
        assert_eq!(store.list_browse_assets(copy_root, 0, 10)?.assets[0].rating, 0);
        assert_eq!(
            fs::read(child.join("before.png"))?,
            fs::read(copy.join("copy.png"))?
        );
        Ok(())
    }

    fn assert_source_query_completed_report(
        store: &mut CatalogStore,
        query_id: Uuid,
        operation_id: Uuid,
        roots: [Uuid; 2],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let report = source_query_rename_operation_report(store, query_id, operation_id)?
            .ok_or("missing query report")?;
        assert_eq!(report.query_id, query_id);
        assert_eq!(
            report
                .entries
                .iter()
                .map(|entry| entry.root_id)
                .collect::<Vec<_>>(),
            roots.to_vec()
        );
        assert_eq!(
            report
                .entries
                .iter()
                .map(|entry| entry.entry.target_name.as_str())
                .collect::<Vec<_>>(),
            vec!["photo-01.png", "photo-02.png"]
        );
        assert!(source_query_rename_operation_report(store, Uuid::new_v4(), operation_id)?.is_none());
        assert!(rename_operation_report(store, roots[0], operation_id)?.is_none());
        assert_eq!(
            store
                .source_query_rename_operation_status(query_id, operation_id)?
                .ok_or("missing query status")?
                .action,
            atlas_catalog_store::UserRenameOperationAction::Undo
        );

        Ok(())
    }

    fn assert_source_query_undo_history(
        store: &mut CatalogStore,
        query_id: Uuid,
        forward_id: Uuid,
        undo_id: Uuid,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let history = store.list_source_query_rename_operations(query_id, None, 10)?;
        assert_eq!(history.operations.len(), 2);
        assert_eq!(history.operations[0].operation_id, undo_id);
        assert_eq!(history.operations[1].operation_id, forward_id);
        assert_eq!(
            history.operations[0].lineage,
            atlas_rename_core::RenameOperationLineage::Undo {
                parent_operation_id: forward_id,
            }
        );
        assert!(
            history
                .operations
                .iter()
                .all(|operation| operation.action == atlas_catalog_store::UserRenameOperationAction::None)
        );
        assert_eq!(
            store
                .source_query_rename_operation_status(query_id, undo_id)?
                .ok_or("missing Undo status")?,
            history.operations[0]
        );
        let report =
            source_query_rename_operation_report(store, query_id, undo_id)?.ok_or("missing Undo report")?;
        assert_eq!(report.entries.len(), 2);
        assert!(
            report
                .entries
                .iter()
                .all(|entry| entry.entry.target_name == "before.png")
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn source_query_batch_commits_two_real_roots_as_one_operation() -> Result<(), Box<dyn std::error::Error>>
    {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        write_png(&first.path().join("before.png"), 1)?;
        fs::copy(first.path().join("before.png"), second.path().join("before.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let a = store
            .apply_scan_report(&scan_root(first.path(), ScanOptions::default())?)?
            .root_id;
        let b = store
            .apply_scan_report(&scan_root(second.path(), ScanOptions::default())?)?
            .root_id;
        store.choose_sources(&[(a, "First".into()), (b, "Second".into())], 1)?;
        let query = store.create_source_query(&[a, b], 1)?;
        let assets = [
            store.list_browse_assets(a, 0, 1)?.assets[0].clone(),
            store.list_browse_assets(b, 0, 1)?.assets[0].clone(),
        ];
        let selections = assets
            .iter()
            .map(|asset| BatchRenameSelection {
                asset_id: asset.asset_id,
                location_id: asset.location_key,
            })
            .collect::<Vec<_>>();
        let context = SourceQueryRenameContext {
            query_id: query.query_id,
            expected_revision: query.revision,
        };
        let preview = prepare_source_query_batch_rename(
            &store,
            context,
            &selections,
            &["photo-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            10,
        )?;
        assert_eq!(preview.entries()[0].target_name, "photo-01.png");
        assert_eq!(preview.entries()[1].target_name, "photo-02.png");
        let operation = preview.into_operation();
        assert_eq!(operation.owner(), RenameOwner::SourceQuery(context));
        execute_prepared_rename(&mut store, &operation, &mut FixedClock { value: 10 })?;
        assert_eq!(
            store.list_browse_assets(a, 0, 1)?.assets[0].location_key,
            assets[0].location_key
        );
        assert_eq!(
            store.list_browse_assets(b, 0, 1)?.assets[0].location_key,
            assets[1].location_key
        );
        assert_eq!(
            fs::read(first.path().join("photo-01.png"))?,
            fs::read(second.path().join("photo-02.png"))?
        );
        let completed = store
            .completed_rename_operation_evidence(operation.operation_id())?
            .ok_or("missing completed batch")?;
        assert_eq!(completed.entries.len(), 2);
        assert_eq!(completed.owner, RenameOwner::SourceQuery(context));
        assert_source_query_completed_report(&mut store, query.query_id, operation.operation_id(), [a, b])?;
        assert_eq!(
            completed
                .entries
                .iter()
                .map(|entry| entry.root_id)
                .collect::<Vec<_>>(),
            vec![a, b]
        );
        assert!(
            store
                .rename_operation_status(a, operation.operation_id())?
                .is_none()
        );
        assert!(matches!(
            prepare_batch_rename_undo(&mut store, a, operation.operation_id(), Uuid::new_v4(), 100),
            Err(RenameExecutionError::InvalidSelectionIdentity)
        ));
        let current = store.source_query(query.query_id)?;
        let fabricated = prepare_source_query_batch_rename(
            &store,
            SourceQueryRenameContext {
                query_id: query.query_id,
                expected_revision: current.revision,
            },
            &selections,
            &["fabricated-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            90,
        )?
        .into_operation()
        .with_undo_parent(operation.operation_id())?;
        assert!(matches!(
            store.prepare_rename_operation(&fabricated),
            Err(CatalogError::RenameUndoParentInvalid)
        ));
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        let removed = store.set_source_query_members(query.query_id, current.revision, &[a], 99)?;
        assert!(
            source_query_rename_operation_report(&mut store, query.query_id, operation.operation_id())?
                .is_some()
        );
        let undo = prepare_source_query_batch_rename_undo(
            &mut store,
            SourceQueryRenameContext {
                query_id: query.query_id,
                expected_revision: removed.revision,
            },
            operation.operation_id(),
            Uuid::new_v4(),
            100,
        )?
        .into_operation();
        execute_prepared_rename(&mut store, &undo, &mut FixedClock { value: 100 })?;
        assert_source_query_undo_history(
            &mut store,
            query.query_id,
            operation.operation_id(),
            undo.operation_id(),
        )?;
        assert!(first.path().join("before.png").exists());
        assert!(second.path().join("before.png").exists());
        assert!(!first.path().join("photo-01.png").exists());
        assert!(!second.path().join("photo-02.png").exists());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn source_query_durable_revision_reservation_and_recovery_are_atomic()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        fs::create_dir(&first)?;
        fs::create_dir(&second)?;
        write_png(&first.join("before.png"), 1)?;
        write_png(&second.join("before.png"), 2)?;
        let config =
            atlas_catalog_store::CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
        let mut store = CatalogStore::open(&config)?;
        let a = store
            .apply_scan_report(&scan_root(&first, ScanOptions::default())?)?
            .root_id;
        let b = store
            .apply_scan_report(&scan_root(&second, ScanOptions::default())?)?
            .root_id;
        store.choose_sources(&[(a, "First".into()), (b, "Second".into())], 1)?;
        let query = store.create_source_query(&[a, b], 1)?;
        let selections = [a, b]
            .iter()
            .map(|root| {
                let asset = store.list_browse_assets(*root, 0, 1)?.assets[0].clone();
                Ok(BatchRenameSelection {
                    asset_id: asset.asset_id,
                    location_id: asset.location_key,
                })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let context = SourceQueryRenameContext {
            query_id: query.query_id,
            expected_revision: query.revision,
        };
        let operation = prepare_source_query_batch_rename(
            &store,
            context,
            &selections,
            &["after-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            10,
        )?
        .into_operation();
        let changed = store.set_source_query_members(query.query_id, query.revision, &[a], 2)?;
        assert!(matches!(
            store.prepare_rename_operation(&operation),
            Err(CatalogError::SourceQueryRevisionConflict { .. })
        ));
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(first.join("before.png").exists() && second.join("before.png").exists());
        let restored = store.set_source_query_members(query.query_id, changed.revision, &[a, b], 3)?;
        let operation = prepare_source_query_batch_rename(
            &store,
            SourceQueryRenameContext {
                query_id: query.query_id,
                expected_revision: restored.revision,
            },
            &selections,
            &["after-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            10,
        )?
        .into_operation();
        let conflicting_root =
            prepare_batch_rename(&store, b, &selections[1..], "other.{ext}", Uuid::new_v4(), 10)?
                .into_operation();
        store.prepare_rename_operation(&operation)?;
        assert!(matches!(
            store.prepare_rename_operation(&conflicting_root),
            Err(CatalogError::RenameTargetCatalogConflict)
        ));
        assert_eq!(store.load_unresolved_rename_operations()?.len(), 1);
        store.set_source_query_members(query.query_id, restored.revision, &[a], 4)?;
        drop(store);
        let mut store = CatalogStore::open(&config)?;
        let recovered = recover_forward_rename(
            &mut store,
            operation.operation_id(),
            &mut FixedClock { value: 100 },
        )?;
        assert_eq!(recovered.published_entries, 2);
        assert!(first.join("after-01.png").exists());
        assert!(second.join("after-02.png").exists());
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn source_query_deduplicates_physical_aliases_but_keeps_identical_copies()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let parent = directory.path().join("parent");
        let child = parent.join("child");
        let copy = directory.path().join("copy");
        fs::create_dir_all(&child)?;
        fs::create_dir(&copy)?;
        write_png(&child.join("before.png"), 1)?;
        fs::copy(child.join("before.png"), copy.join("before.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let a = store
            .apply_scan_report(&scan_root(
                &parent,
                ScanOptions {
                    recursive: true,
                    ..ScanOptions::default()
                },
            )?)?
            .root_id;
        let b = store
            .apply_scan_report(&scan_root(&child, ScanOptions::default())?)?
            .root_id;
        let c = store
            .apply_scan_report(&scan_root(&copy, ScanOptions::default())?)?
            .root_id;
        store.choose_sources(
            &[(a, "Parent".into()), (b, "Child".into()), (c, "Copy".into())],
            1,
        )?;
        store.set_preferred_scan_depth(a, atlas_library_scanner::ScanDepth::Recursive)?;
        let query = store.create_source_query(&[a, b, c], 1)?;
        let selections = [b, a, c]
            .iter()
            .map(|root| {
                let asset = store.list_browse_assets(*root, 0, 1)?.assets[0].clone();
                Ok(BatchRenameSelection {
                    asset_id: asset.asset_id,
                    location_id: asset.location_key,
                })
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let context = SourceQueryRenameContext {
            query_id: query.query_id,
            expected_revision: query.revision,
        };
        let operation = prepare_source_query_batch_rename(
            &store,
            context,
            &selections,
            &["after-", "{seq:00}", ".", "{ext}"].concat(),
            Uuid::new_v4(),
            10,
        )?
        .into_operation();
        assert_eq!(operation.entries().len(), 2);
        assert_eq!(
            operation.entries()[1]
                .target_path()
                .to_path_buf()?
                .file_name()
                .and_then(|name| name.to_str()),
            Some("after-02.png")
        );
        let conflict =
            prepare_batch_rename(&store, a, &selections[1..2], "conflict.{ext}", Uuid::new_v4(), 10)?
                .into_operation();
        store.prepare_rename_operation(&conflict)?;
        assert!(matches!(
            store.prepare_rename_operation(&operation),
            Err(CatalogError::RenameTargetCatalogConflict)
        ));
        rollback_forward_rename(&mut store, conflict.operation_id(), &mut FixedClock { value: 20 })?;
        execute_prepared_rename(&mut store, &operation, &mut FixedClock { value: 30 })?;
        assert_eq!(
            store
                .resolve_native_location(selections[1].asset_id, selections[1].location_id)?
                .path,
            child.join("after-01.png").canonicalize()?
        );
        assert!(copy.join("after-02.png").exists());
        assert_eq!(
            fs::read(child.join("after-01.png"))?,
            fs::read(copy.join("after-02.png"))?
        );
        Ok(())
    }

    fn assert_source_query_resume_report(
        store: &mut CatalogStore,
        query_id: Uuid,
        operation_id: Uuid,
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            store
                .source_query_rename_operation_status(query_id, operation_id)?
                .ok_or("missing recoverable status")?
                .action,
            atlas_catalog_store::UserRenameOperationAction::Resume
        );
        assert_eq!(
            source_query_rename_operation_report(store, query_id, operation_id)?
                .ok_or("missing recoverable report")?
                .entries
                .len(),
            2
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    fn assert_source_query_conflict_report(
        store: &mut CatalogStore,
        query_id: Uuid,
        operation_id: Uuid,
        roots: [Uuid; 2],
        directories: [&Path; 2],
        original: &[Vec<u8>; 2],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let [first, second] = directories;
        let saved = first.join("saved-original.png");
        fs::rename(first.join("after-01.png"), &saved)?;
        fs::write(first.join("after-01.png"), b"third-party")?;
        assert!(matches!(
            recover_forward_rename(store, operation_id, &mut FixedClock { value: 100 }),
            Err(RenameExecutionError::RecoveryConflict)
        ));
        let status = store
            .source_query_rename_operation_status(query_id, operation_id)?
            .ok_or("missing attention status")?;
        assert_eq!(
            status.action,
            atlas_catalog_store::UserRenameOperationAction::ReviewSourceQuery
        );
        let report = source_query_rename_operation_report(store, query_id, operation_id)?
            .ok_or("missing attention report")?;
        assert!(report.attention_required);
        assert_eq!(
            report
                .entries
                .iter()
                .map(|entry| entry.root_id)
                .collect::<Vec<_>>(),
            roots.to_vec()
        );
        assert_eq!(fs::read(saved)?, original[0]);
        assert_eq!(fs::read(first.join("after-01.png"))?, b"third-party");
        assert_eq!(fs::read(second.join("after-02.png"))?, original[1]);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn source_query_partial_staging_publication_and_catalogue_recover_as_one_batch()
    -> Result<(), Box<dyn std::error::Error>> {
        for (boundary, conflict) in [
            (
                ExecutionBoundary::AfterMutation {
                    phase: MutationPhase::Stage,
                    entry_index: 0,
                },
                false,
            ),
            (
                ExecutionBoundary::AfterMutation {
                    phase: MutationPhase::Publish,
                    entry_index: 0,
                },
                false,
            ),
            (ExecutionBoundary::BeforeCatalogCommit, false),
            (ExecutionBoundary::BeforeCatalogCommit, true),
        ] {
            let directory = tempfile::tempdir()?;
            let first = directory.path().join("first");
            let second = directory.path().join("second");
            fs::create_dir(&first)?;
            fs::create_dir(&second)?;
            write_png(&first.join("before.png"), 1)?;
            write_png(&second.join("before.png"), 2)?;
            let original = [
                fs::read(first.join("before.png"))?,
                fs::read(second.join("before.png"))?,
            ];
            let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
            let mut store = CatalogStore::open(&config)?;
            let a = store
                .apply_scan_report(&scan_root(&first, ScanOptions::default())?)?
                .root_id;
            let b = store
                .apply_scan_report(&scan_root(&second, ScanOptions::default())?)?
                .root_id;
            store.choose_sources(&[(a, "First".into()), (b, "Second".into())], 1)?;
            let query = store.create_source_query(&[a, b], 1)?;
            let selections = [a, b]
                .iter()
                .map(|root| {
                    let asset = store.list_browse_assets(*root, 0, 1)?.assets[0].clone();
                    Ok(BatchRenameSelection {
                        asset_id: asset.asset_id,
                        location_id: asset.location_key,
                    })
                })
                .collect::<Result<Vec<_>, CatalogError>>()?;
            let operation = prepare_source_query_batch_rename(
                &store,
                SourceQueryRenameContext {
                    query_id: query.query_id,
                    expected_revision: query.revision,
                },
                &selections,
                &["after-", "{seq:00}", ".", "{ext}"].concat(),
                Uuid::new_v4(),
                10,
            )?
            .into_operation();
            let mut hook = FailAtBoundary {
                target: boundary,
                hit: false,
            };
            assert!(matches!(
                execute_prepared_rename_with_hook(
                    &mut store,
                    &operation,
                    &mut FixedClock { value: 10 },
                    &mut hook
                ),
                Err(RenameExecutionError::ClockUnavailable)
            ));
            assert!(hook.hit);
            store.set_source_query_members(query.query_id, query.revision, &[a], 11)?;
            drop(store);
            let mut reopened = CatalogStore::open(&config)?;
            assert_source_query_resume_report(&mut reopened, query.query_id, operation.operation_id())?;
            if conflict {
                assert_source_query_conflict_report(
                    &mut reopened,
                    query.query_id,
                    operation.operation_id(),
                    [a, b],
                    [&first, &second],
                    &original,
                )?;
                continue;
            }
            let receipt = recover_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock { value: 100 },
            )?;
            assert_eq!(receipt.published_entries, 2);
            assert_eq!(
                recover_forward_rename(
                    &mut reopened,
                    operation.operation_id(),
                    &mut FixedClock { value: 101 }
                )?,
                receipt
            );
            assert_eq!(fs::read(first.join("after-01.png"))?, original[0]);
            assert_eq!(fs::read(second.join("after-02.png"))?, original[1]);
            assert!(reopened.load_unresolved_rename_operations()?.is_empty());
            let query = reopened.source_query(query.query_id)?;
            let undo = prepare_source_query_batch_rename_undo(
                &mut reopened,
                SourceQueryRenameContext {
                    query_id: query.query_id,
                    expected_revision: query.revision,
                },
                operation.operation_id(),
                Uuid::new_v4(),
                200,
            )?
            .into_operation();
            execute_prepared_rename(&mut reopened, &undo, &mut FixedClock { value: 200 })?;
            assert_eq!(fs::read(first.join("before.png"))?, original[0]);
            assert_eq!(fs::read(second.join("before.png"))?, original[1]);
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn batch_preview_rejects_stale_or_cross_root_location_capabilities()
    -> Result<(), Box<dyn std::error::Error>> {
        let first_directory = tempfile::tempdir()?;
        let second_directory = tempfile::tempdir()?;
        write_png(&first_directory.path().join("first.png"), 1)?;
        write_png(&second_directory.path().join("second.png"), 2)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first_summary =
            store.apply_scan_report(&scan_root(first_directory.path(), ScanOptions::default())?)?;
        let second_summary =
            store.apply_scan_report(&scan_root(second_directory.path(), ScanOptions::default())?)?;
        let first = store.list_browse_assets(first_summary.root_id, 0, 1)?.assets[0].clone();
        let second = store.list_browse_assets(second_summary.root_id, 0, 1)?.assets[0].clone();

        assert!(matches!(
            prepare_batch_rename(
                &store,
                first_summary.root_id,
                &[BatchRenameSelection {
                    asset_id: second.asset_id,
                    location_id: second.location_key,
                }],
                "renamed.{ext}",
                Uuid::new_v4(),
                10,
            ),
            Err(RenameExecutionError::InvalidSelectionIdentity)
        ));

        let preview = prepare_batch_rename(
            &store,
            first_summary.root_id,
            &[BatchRenameSelection {
                asset_id: first.asset_id,
                location_id: first.location_key,
            }],
            "renamed.{ext}",
            Uuid::new_v4(),
            10,
        )?;
        write_png(&first_directory.path().join("first.png"), 9)?;
        assert!(matches!(
            execute_prepared_rename(
                &mut store,
                &preview.into_operation(),
                &mut FixedClock { value: 10 },
            ),
            Err(RenameExecutionError::ExecutionPreviewStale)
        ));
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(!first_directory.path().join("renamed.png").exists());
        assert!(matches!(
            prepare_batch_rename(
                &store,
                first_summary.root_id,
                &[BatchRenameSelection {
                    asset_id: first.asset_id,
                    location_id: first.location_key,
                }],
                "renamed.{ext}",
                Uuid::new_v4(),
                10,
            ),
            Err(RenameExecutionError::SourceChanged)
        ));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn forward_execution_publishes_and_checkpoints_every_entry() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let mut clock = FixedClock::default();

        let receipt = execute_prepared_rename(&mut store, &operation, &mut clock)?;

        assert_eq!(receipt.operation_id, operation.operation_id());
        assert_eq!(receipt.revision, 6);
        assert_eq!(receipt.state, RenameOperationState::Completed);
        assert_eq!(receipt.published_entries, 1);
        assert!(!directory.path().join("before.png").exists());
        assert!(directory.path().join("after.png").exists());
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert_eq!(
            store.completed_rename_operation(operation.operation_id())?,
            Some(atlas_catalog_store::CompletedRenameOperation {
                operation_id: operation.operation_id(),
                revision: 6,
                entry_count: 1,
            })
        );
        let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].relative_path, "after.png");
        assert_eq!(page.assets[0].asset_id, operation.entries()[0].asset_id());
        assert_eq!(page.assets[0].location_key, operation.entries()[0].location_id());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn forward_execution_uses_staging_to_complete_a_swap() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("a.png", "b.png"), ("b.png", "a.png")])?;
        let first_before = fs::read(&first)?;
        let second_before = fs::read(&second)?;
        let mut clock = FixedClock::default();

        let receipt = execute_prepared_rename(&mut store, &operation, &mut clock)?;

        assert_eq!(receipt.revision, 8);
        assert_eq!(fs::read(first)?, second_before);
        assert_eq!(fs::read(second)?, first_before);
        assert!(operation.entries().iter().all(|entry| {
            entry
                .staging_path()
                .to_path_buf()
                .is_ok_and(|path| !path.exists())
        }));
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
        let first_entry = &operation.entries()[0];
        let second_entry = &operation.entries()[1];
        assert!(page.assets.iter().any(|asset| {
            asset.relative_path == "b.png"
                && asset.asset_id == first_entry.asset_id()
                && asset.location_key == first_entry.location_id()
        }));
        assert!(page.assets.iter().any(|asset| {
            asset.relative_path == "a.png"
                && asset.asset_id == second_entry.asset_id()
                && asset.location_key == second_entry.location_id()
        }));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn thousand_file_cycle_preserves_every_byte_and_catalogue_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        const FILE_COUNT: usize = 1_000;

        let directory = tempfile::tempdir()?;
        let names = (0..FILE_COUNT)
            .map(|index| format!("chaos-{index:04}.png"))
            .collect::<Vec<_>>();
        let owned_pairs = names
            .iter()
            .enumerate()
            .map(|(index, source)| (source.clone(), names[(index + 1) % FILE_COUNT].clone()))
            .collect::<Vec<_>>();
        let pairs = owned_pairs
            .iter()
            .map(|(source, target)| (source.as_str(), target.as_str()))
            .collect::<Vec<_>>();
        let (mut store, _config, operation) = journal_fixture(directory.path(), &pairs)?;
        let bytes_before = names
            .iter()
            .map(|name| fs::read(directory.path().join(name)))
            .collect::<Result<Vec<_>, _>>()?;
        let expected_locations = operation
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                (
                    entry.asset_id(),
                    entry.location_id(),
                    names[(index + 1) % FILE_COUNT].clone(),
                )
            })
            .collect::<Vec<_>>();

        let receipt = execute_prepared_rename(&mut store, &operation, &mut FixedClock::default())?;

        assert_eq!(receipt.state, RenameOperationState::Completed);
        assert_eq!(receipt.published_entries, FILE_COUNT);
        for (index, bytes) in bytes_before.iter().enumerate() {
            assert_eq!(
                fs::read(directory.path().join(&names[(index + 1) % FILE_COUNT]))?,
                *bytes
            );
        }
        assert!(operation.entries().iter().all(|entry| {
            entry
                .staging_path()
                .to_path_buf()
                .is_ok_and(|path| !path.exists())
        }));
        let page = store.list_browse_assets(operation.root_id(), 0, FILE_COUNT)?;
        assert_eq!(page.total, FILE_COUNT);
        let actual_locations = page
            .assets
            .into_iter()
            .map(|asset| (asset.asset_id, (asset.location_key, asset.relative_path)))
            .collect::<HashMap<_, _>>();
        assert_eq!(actual_locations.len(), FILE_COUNT);
        for (asset_id, location_id, target_name) in expected_locations {
            let actual = actual_locations
                .get(&asset_id)
                .ok_or("renamed asset missing from catalogue")?;
            assert_eq!(actual.0, location_id);
            assert_eq!(actual.1, target_name);
        }
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        store.quick_check()?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn undo_preview_is_redacted_and_does_not_mutate_or_journal() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("a.png", "b.png"), ("b.png", "a.png")])?;
        execute_prepared_rename(&mut store, &operation, &mut FixedClock::default())?;
        let first_after_forward = fs::read(&first)?;
        let second_after_forward = fs::read(&second)?;
        let undo_operation_id = Uuid::new_v4();

        let preview = prepare_batch_rename_undo(
            &mut store,
            operation.root_id(),
            operation.operation_id(),
            undo_operation_id,
            100,
        )?;

        assert_eq!(preview.operation_id(), undo_operation_id);
        assert_eq!(preview.entries().len(), 2);
        assert!(preview.entries().iter().any(|entry| {
            entry.asset_id == operation.entries()[0].asset_id()
                && entry.location_id == operation.entries()[0].location_id()
                && entry.source_name == "b.png"
                && entry.target_name == "a.png"
        }));
        assert!(preview.entries().iter().any(|entry| {
            entry.asset_id == operation.entries()[1].asset_id()
                && entry.location_id == operation.entries()[1].location_id()
                && entry.source_name == "a.png"
                && entry.target_name == "b.png"
        }));
        assert_eq!(fs::read(first)?, first_after_forward);
        assert_eq!(fs::read(second)?, second_after_forward);
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(store.completed_rename_operation(undo_operation_id)?.is_none());
        assert_eq!(
            preview.into_operation().lineage(),
            RenameOperationLineage::Undo {
                parent_operation_id: operation.operation_id(),
            }
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn undo_preview_checks_expected_root_before_native_preflight() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("after.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        execute_prepared_rename(&mut store, &operation, &mut FixedClock::default())?;
        fs::remove_file(target)?;
        let wrong_root_id = if operation.root_id() == Uuid::from_u128(1) {
            Uuid::from_u128(2)
        } else {
            Uuid::from_u128(1)
        };
        let undo_operation_id = Uuid::new_v4();

        assert!(matches!(
            prepare_batch_rename_undo(
                &mut store,
                wrong_root_id,
                operation.operation_id(),
                undo_operation_id,
                100,
            ),
            Err(RenameExecutionError::InvalidSelectionIdentity)
        ));
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(store.completed_rename_operation(undo_operation_id)?.is_none());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn undo_preview_revalidates_again_at_confirmation_before_any_mutation()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let target = directory.path().join("after.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        execute_prepared_rename(&mut store, &operation, &mut FixedClock::default())?;
        let undo_operation_id = Uuid::new_v4();
        let preview = prepare_batch_rename_undo(
            &mut store,
            operation.root_id(),
            operation.operation_id(),
            undo_operation_id,
            100,
        )?;
        fs::remove_file(&target)?;
        write_png(&target, 9)?;
        let replacement_bytes = fs::read(&target)?;

        assert!(matches!(
            execute_prepared_rename(&mut store, &preview.into_operation(), &mut FixedClock::default(),),
            Err(RenameExecutionError::ExecutionPreviewStale)
        ));
        assert!(!source.exists());
        assert_eq!(fs::read(target)?, replacement_bytes);
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(store.completed_rename_operation(undo_operation_id)?.is_none());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn undo_is_a_new_operation_that_restores_a_swap_and_catalogue_identities()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("a.png", "b.png"), ("b.png", "a.png")])?;
        let first_before = fs::read(&first)?;
        let second_before = fs::read(&second)?;
        let first_asset = operation.entries()[0].asset_id();
        let first_location = operation.entries()[0].location_id();
        let second_asset = operation.entries()[1].asset_id();
        let second_location = operation.entries()[1].location_id();
        let mut clock = FixedClock::default();

        execute_prepared_rename(&mut store, &operation, &mut clock)?;
        let undo_operation_id = Uuid::new_v4();
        let receipt = execute_rename_undo(
            &mut store,
            operation.operation_id(),
            undo_operation_id,
            100,
            &mut clock,
        )?;

        assert_eq!(receipt.operation_id, undo_operation_id);
        assert_eq!(receipt.state, RenameOperationState::Completed);
        assert_eq!(receipt.published_entries, 2);
        assert_eq!(fs::read(&first)?, first_before);
        assert_eq!(fs::read(&second)?, second_before);
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(
            store
                .completed_rename_operation(operation.operation_id())?
                .is_some()
        );
        assert!(store.completed_rename_operation(undo_operation_id)?.is_some());
        let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
        assert!(page.assets.iter().any(|asset| {
            asset.relative_path == "a.png"
                && asset.asset_id == first_asset
                && asset.location_key == first_location
        }));
        assert!(page.assets.iter().any(|asset| {
            asset.relative_path == "b.png"
                && asset.asset_id == second_asset
                && asset.location_key == second_location
        }));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn undo_rejects_same_size_timestamp_third_party_replacement_before_any_mutation()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let target = directory.path().join("after.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let mut clock = FixedClock::default();
        execute_prepared_rename(&mut store, &operation, &mut clock)?;
        let original_metadata = fs::metadata(&target)?;
        let replacement = directory.path().join("replacement.png");
        let replacement_bytes = vec![0xA5; usize::try_from(original_metadata.len())?];
        fs::write(&replacement, &replacement_bytes)?;
        fs::File::options()
            .write(true)
            .open(&replacement)?
            .set_times(fs::FileTimes::new().set_modified(original_metadata.modified()?))?;
        fs::remove_file(&target)?;
        fs::rename(&replacement, &target)?;
        assert_eq!(fs::metadata(&target)?.len(), original_metadata.len());
        assert_eq!(fs::metadata(&target)?.modified()?, original_metadata.modified()?);
        let undo_operation_id = Uuid::new_v4();

        assert!(matches!(
            prepare_rename_undo(&mut store, operation.operation_id(), undo_operation_id, 100,),
            Err(RenameExecutionError::UndoPreflight(
                NativeRenamePreflightError::SourceChanged
            ))
        ));
        assert!(!source.exists());
        assert_eq!(fs::read(&target)?, replacement_bytes);
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        assert!(store.completed_rename_operation(undo_operation_id)?.is_none());
        let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].relative_path, "after.png");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn interrupted_undo_recovers_idempotently_from_its_new_operation_id()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let target = directory.path().join("after.png");
        let (mut store, config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let original_bytes = fs::read(&source)?;
        execute_prepared_rename(&mut store, &operation, &mut FixedClock::default())?;
        let undo_operation_id = Uuid::new_v4();
        let undo = prepare_rename_undo(&mut store, operation.operation_id(), undo_operation_id, 100)?;
        let mut hook = FailAtBoundary {
            target: ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Publish,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(matches!(
            execute_prepared_rename_with_hook(&mut store, &undo, &mut FixedClock::default(), &mut hook,),
            Err(RenameExecutionError::ClockUnavailable)
        ));
        assert!(hook.hit);
        assert!(source.exists());
        assert!(!target.exists());
        let unresolved = store.load_unresolved_rename_operations()?;
        assert_eq!(unresolved.len(), 1);
        assert_eq!(
            unresolved[0].lineage,
            RenameOperationLineage::Undo {
                parent_operation_id: operation.operation_id(),
            }
        );
        drop(store);

        let mut reopened = CatalogStore::open(&config)?;
        assert_eq!(
            reopened.load_unresolved_rename_operations()?[0].lineage,
            RenameOperationLineage::Undo {
                parent_operation_id: operation.operation_id(),
            }
        );
        let receipt = recover_forward_rename(&mut reopened, undo_operation_id, &mut FixedClock::default())?;
        assert_eq!(receipt.operation_id, undo_operation_id);
        assert_eq!(receipt.state, RenameOperationState::Completed);
        assert_eq!(fs::read(&source)?, original_bytes);
        assert!(!target.exists());
        assert_eq!(
            recover_forward_rename(&mut reopened, undo_operation_id, &mut FixedClock::default(),)?,
            receipt
        );
        assert_eq!(
            reopened
                .completed_rename_operation_evidence(undo_operation_id)?
                .ok_or("completed Undo evidence missing")?
                .lineage,
            RenameOperationLineage::Undo {
                parent_operation_id: operation.operation_id(),
            }
        );
        Ok(())
    }

    struct FailAtBoundary {
        target: ExecutionBoundary,
        hit: bool,
    }

    impl ExecutionHook for FailAtBoundary {
        fn reach(&mut self, boundary: ExecutionBoundary) -> Result<(), RenameExecutionError> {
            if boundary == self.target {
                self.hit = true;
                return Err(RenameExecutionError::ClockUnavailable);
            }
            Ok(())
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn persisted_report_is_exhaustive_redacted_and_marks_operation_attention()
    -> Result<(), Box<dyn std::error::Error>> {
        let completed_directory = tempfile::tempdir()?;
        let (mut completed_store, _config, completed_operation) = journal_fixture(
            completed_directory.path(),
            &[("before-a.png", "after-a.png"), ("before-b.png", "after-b.png")],
        )?;
        execute_prepared_rename(
            &mut completed_store,
            &completed_operation,
            &mut FixedClock::default(),
        )?;
        let completed = rename_operation_report(
            &mut completed_store,
            completed_operation.root_id(),
            completed_operation.operation_id(),
        )?
        .ok_or("completed rename report missing")?;
        assert_eq!(completed.state, RenameOperationState::Completed);
        assert_eq!(completed.entries.len(), 2);
        assert!(!completed.attention_required);
        assert_eq!(completed.entries[0].source_name, "before-a.png");
        assert_eq!(completed.entries[0].target_name, "after-a.png");
        assert!(
            completed
                .entries
                .iter()
                .all(|entry| { entry.state == RenameEntryState::Completed && !entry.attention_required })
        );
        let completed_debug = format!("{completed:?}");
        assert!(!completed_debug.contains(&completed_directory.path().to_string_lossy().into_owned()));
        assert!(!completed_debug.contains(".iv-stage"));

        let conflicted_directory = tempfile::tempdir()?;
        let (mut conflicted_store, _config, conflicted_operation) = journal_fixture(
            conflicted_directory.path(),
            &[("conflict-before.png", "conflict-after.png")],
        )?;
        let mut hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(matches!(
            execute_prepared_rename_with_hook(
                &mut conflicted_store,
                &conflicted_operation,
                &mut FixedClock::default(),
                &mut hook,
            ),
            Err(RenameExecutionError::ClockUnavailable)
        ));
        write_png(&conflicted_directory.path().join("conflict-after.png"), 99)?;
        assert!(matches!(
            recover_forward_rename(
                &mut conflicted_store,
                conflicted_operation.operation_id(),
                &mut FixedClock::default(),
            ),
            Err(RenameExecutionError::RecoveryConflict)
        ));
        let conflicted = rename_operation_report(
            &mut conflicted_store,
            conflicted_operation.root_id(),
            conflicted_operation.operation_id(),
        )?
        .ok_or("attention rename report missing")?;
        assert_eq!(conflicted.state, RenameOperationState::NeedsAttention);
        assert!(conflicted.attention_required);
        assert_eq!(conflicted.entries.len(), 1);
        assert_eq!(conflicted.entries[0].state, RenameEntryState::Staged);
        assert!(!conflicted.entries[0].attention_required);
        assert!(
            rename_operation_report(
                &mut conflicted_store,
                Uuid::new_v4(),
                conflicted_operation.operation_id(),
            )?
            .is_none()
        );
        Ok(())
    }

    #[cfg(windows)]
    struct FailWithWindowsMutationError {
        target: ExecutionBoundary,
        raw_os_error: i32,
        hit: bool,
    }

    #[cfg(windows)]
    impl ExecutionHook for FailWithWindowsMutationError {
        fn reach(&mut self, boundary: ExecutionBoundary) -> Result<(), RenameExecutionError> {
            if boundary != self.target {
                return Ok(());
            }
            self.hit = true;
            let source = NativeRenameMutationError::Io(std::io::Error::from_raw_os_error(self.raw_os_error));
            match boundary {
                ExecutionBoundary::BeforeMutation {
                    phase: MutationPhase::Stage,
                    entry_index,
                } => Err(RenameExecutionError::Stage { entry_index, source }),
                ExecutionBoundary::BeforeMutation {
                    phase: MutationPhase::Publish,
                    entry_index,
                } => Err(RenameExecutionError::Publish { entry_index, source }),
                _ => unreachable!("Windows mutation fault requires a pre-mutation boundary"),
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_storage_and_permission_faults_resume_without_loss() -> Result<(), Box<dyn std::error::Error>> {
        const ERROR_ACCESS_DENIED: i32 = 5;
        const ERROR_DISK_FULL: i32 = 112;

        for (phase, raw_os_error) in [
            (MutationPhase::Stage, ERROR_DISK_FULL),
            (MutationPhase::Publish, ERROR_ACCESS_DENIED),
        ] {
            let directory = tempfile::tempdir()?;
            let (mut store, config, operation) =
                journal_fixture(directory.path(), &[("before.png", "after.png")])?;
            let entry = &operation.entries()[0];
            let source = entry.source_path().to_path_buf()?;
            let staging = entry.staging_path().to_path_buf()?;
            let target = entry.target_path().to_path_buf()?;
            let original_bytes = fs::read(&source)?;
            let boundary = ExecutionBoundary::BeforeMutation {
                phase,
                entry_index: 0,
            };
            let mut hook = FailWithWindowsMutationError {
                target: boundary,
                raw_os_error,
                hit: false,
            };

            let error = execute_prepared_rename_with_hook(
                &mut store,
                &operation,
                &mut FixedClock::default(),
                &mut hook,
            )
            .err()
            .ok_or("injected Windows mutation fault did not stop execution")?;
            let native_error = match (phase, error) {
                (
                    MutationPhase::Stage,
                    RenameExecutionError::Stage {
                        entry_index: 0,
                        source: NativeRenameMutationError::Io(source),
                    },
                )
                | (
                    MutationPhase::Publish,
                    RenameExecutionError::Publish {
                        entry_index: 0,
                        source: NativeRenameMutationError::Io(source),
                    },
                ) => source,
                (_, error) => {
                    return Err(format!("unexpected injected mutation failure: {error:?}").into());
                }
            };
            assert!(hook.hit);
            assert_eq!(native_error.raw_os_error(), Some(raw_os_error));
            let present = [&source, &staging, &target]
                .into_iter()
                .filter(|path| path.exists())
                .collect::<Vec<_>>();
            assert_eq!(present.len(), 1);
            assert_eq!(fs::read(present[0])?, original_bytes);
            drop(store);

            let mut reopened = CatalogStore::open(&config)?;
            let receipt = recover_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock::default(),
            )?;
            assert_eq!(receipt.state, RenameOperationState::Completed);
            assert!(!source.exists());
            assert!(!staging.exists());
            assert_eq!(fs::read(&target)?, original_bytes);
            assert!(reopened.load_unresolved_rename_operations()?.is_empty());
            reopened.quick_check()?;
        }
        Ok(())
    }

    struct FailAtRollbackBoundary {
        target: RollbackBoundary,
        hit: bool,
    }

    impl RollbackHook for FailAtRollbackBoundary {
        fn reach(&mut self, boundary: RollbackBoundary) -> Result<(), RenameExecutionError> {
            if boundary == self.target {
                self.hit = true;
                return Err(RenameExecutionError::ClockUnavailable);
            }
            Ok(())
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rollback_cancels_prepared_idempotently_and_requires_undo_after_completion()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let (mut store, _config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let original = fs::read(&source)?;
        store.prepare_rename_operation(&operation)?;

        let receipt =
            rollback_forward_rename(&mut store, operation.operation_id(), &mut FixedClock::default())?;
        assert_eq!(receipt.state, RenameOperationState::Cancelled);
        assert_eq!(receipt.closed_entries, 1);
        assert_eq!(fs::read(&source)?, original);
        assert_eq!(
            rollback_forward_rename(&mut store, operation.operation_id(), &mut FixedClock::default(),)?,
            receipt
        );

        let second_directory = tempfile::tempdir()?;
        let (mut second_store, _config, completed) =
            journal_fixture(second_directory.path(), &[("before.png", "after.png")])?;
        execute_prepared_rename(&mut second_store, &completed, &mut FixedClock::default())?;
        assert!(matches!(
            rollback_forward_rename(
                &mut second_store,
                completed.operation_id(),
                &mut FixedClock::default(),
            ),
            Err(RenameExecutionError::RollbackRequiresUndo)
        ));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rollback_restores_partial_staging_and_publication_of_a_swap() -> Result<(), Box<dyn std::error::Error>>
    {
        let forward_boundaries = [
            ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Published,
                entry_index: 0,
            },
        ];
        for forward_boundary in forward_boundaries {
            let directory = tempfile::tempdir()?;
            let first = directory.path().join("a.png");
            let second = directory.path().join("b.png");
            let (mut store, config, operation) =
                journal_fixture(directory.path(), &[("a.png", "b.png"), ("b.png", "a.png")])?;
            let first_before = fs::read(&first)?;
            let second_before = fs::read(&second)?;
            let mut forward_hook = FailAtBoundary {
                target: forward_boundary,
                hit: false,
            };
            assert!(
                execute_prepared_rename_with_hook(
                    &mut store,
                    &operation,
                    &mut FixedClock::default(),
                    &mut forward_hook,
                )
                .is_err()
            );
            assert!(forward_hook.hit);
            drop(store);

            let mut reopened = CatalogStore::open(&config)?;
            let receipt = rollback_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock::default(),
            )?;
            assert_eq!(receipt.state, RenameOperationState::RolledBack);
            assert_eq!(receipt.closed_entries, 2);
            assert_eq!(fs::read(&first)?, first_before);
            assert_eq!(fs::read(&second)?, second_before);
            assert!(operation.entries().iter().all(|entry| {
                entry
                    .staging_path()
                    .to_path_buf()
                    .is_ok_and(|path| !path.exists())
            }));
            let page = reopened.list_browse_assets(operation.root_id(), 0, 10)?;
            assert!(page.assets.iter().any(|asset| asset.relative_path == "a.png"));
            assert!(page.assets.iter().any(|asset| asset.relative_path == "b.png"));
            assert_eq!(
                rollback_forward_rename(
                    &mut reopened,
                    operation.operation_id(),
                    &mut FixedClock::default(),
                )?,
                receipt
            );
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rollback_restores_a_catalog_pending_three_file_cycle() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("a.png");
        let second = directory.path().join("b.png");
        let third = directory.path().join("c.png");
        let (mut store, config, operation) = journal_fixture(
            directory.path(),
            &[("a.png", "b.png"), ("b.png", "c.png"), ("c.png", "a.png")],
        )?;
        let before = [fs::read(&first)?, fs::read(&second)?, fs::read(&third)?];
        let mut forward_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterOperationCheckpoint(RenameOperationState::CatalogPending),
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut store,
                &operation,
                &mut FixedClock::default(),
                &mut forward_hook,
            )
            .is_err()
        );
        assert!(forward_hook.hit);
        drop(store);

        let mut reopened = CatalogStore::open(&config)?;
        let receipt = rollback_forward_rename(
            &mut reopened,
            operation.operation_id(),
            &mut FixedClock::default(),
        )?;
        assert_eq!(receipt.state, RenameOperationState::RolledBack);
        assert_eq!(receipt.closed_entries, 3);
        assert_eq!(fs::read(first)?, before[0]);
        assert_eq!(fs::read(second)?, before[1]);
        assert_eq!(fs::read(third)?, before[2]);
        assert!(operation.entries().iter().all(|entry| {
            entry
                .staging_path()
                .to_path_buf()
                .is_ok_and(|path| !path.exists())
        }));
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn every_rollback_boundary_resumes_without_losing_or_duplicating_a_file()
    -> Result<(), Box<dyn std::error::Error>> {
        let boundaries = [
            RollbackBoundary::BeforeOperationCheckpoint(RenameOperationState::RollingBack),
            RollbackBoundary::AfterOperationCheckpoint(RenameOperationState::RollingBack),
            RollbackBoundary::BeforeMutation {
                phase: RollbackMutationPhase::Restage,
                entry_index: 0,
            },
            RollbackBoundary::AfterMutation {
                phase: RollbackMutationPhase::Restage,
                entry_index: 0,
            },
            RollbackBoundary::BeforeEntryCheckpoint {
                state: RenameEntryState::RollingBack,
                entry_index: 0,
            },
            RollbackBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::RollingBack,
                entry_index: 0,
            },
            RollbackBoundary::BeforeMutation {
                phase: RollbackMutationPhase::Restore,
                entry_index: 0,
            },
            RollbackBoundary::AfterMutation {
                phase: RollbackMutationPhase::Restore,
                entry_index: 0,
            },
            RollbackBoundary::BeforeEntryCheckpoint {
                state: RenameEntryState::RolledBack,
                entry_index: 0,
            },
            RollbackBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::RolledBack,
                entry_index: 0,
            },
            RollbackBoundary::BeforeOperationCheckpoint(RenameOperationState::RolledBack),
            RollbackBoundary::AfterOperationCheckpoint(RenameOperationState::RolledBack),
        ];

        for boundary in boundaries {
            let directory = tempfile::tempdir()?;
            let (mut store, config, operation) =
                journal_fixture(directory.path(), &[("before.png", "after.png")])?;
            let entry = &operation.entries()[0];
            let source = entry.source_path().to_path_buf()?;
            let staging = entry.staging_path().to_path_buf()?;
            let target = entry.target_path().to_path_buf()?;
            let original = fs::read(&source)?;
            let mut forward_hook = FailAtBoundary {
                target: ExecutionBoundary::AfterEntryCheckpoint {
                    state: RenameEntryState::Published,
                    entry_index: 0,
                },
                hit: false,
            };
            assert!(
                execute_prepared_rename_with_hook(
                    &mut store,
                    &operation,
                    &mut FixedClock::default(),
                    &mut forward_hook,
                )
                .is_err()
            );
            let mut rollback_hook = FailAtRollbackBoundary {
                target: boundary,
                hit: false,
            };
            assert!(matches!(
                rollback_forward_rename_with_hook(
                    &mut store,
                    operation.operation_id(),
                    &mut FixedClock::default(),
                    &mut rollback_hook,
                ),
                Err(RenameExecutionError::ClockUnavailable)
            ));
            assert!(rollback_hook.hit, "fault boundary was not reached: {boundary:?}");
            let copies = [&source, &staging, &target]
                .into_iter()
                .filter(|path| path.exists())
                .count();
            assert_eq!(
                copies, 1,
                "rollback boundary duplicated or lost the file: {boundary:?}"
            );
            drop(store);

            let mut reopened = CatalogStore::open(&config)?;
            let receipt = rollback_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock::default(),
            )?;
            assert_eq!(receipt.state, RenameOperationState::RolledBack);
            assert_eq!(fs::read(&source)?, original);
            assert!(!staging.exists());
            assert!(!target.exists());
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn startup_recovery_resumes_an_interrupted_rollback() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let (mut store, config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let source = operation.entries()[0].source_path().to_path_buf()?;
        let original = fs::read(&source)?;
        let mut forward_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Published,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut store,
                &operation,
                &mut FixedClock::default(),
                &mut forward_hook,
            )
            .is_err()
        );
        let mut rollback_hook = FailAtRollbackBoundary {
            target: RollbackBoundary::AfterMutation {
                phase: RollbackMutationPhase::Restore,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            rollback_forward_rename_with_hook(
                &mut store,
                operation.operation_id(),
                &mut FixedClock::default(),
                &mut rollback_hook,
            )
            .is_err()
        );
        drop(store);

        let mut reopened = CatalogStore::open(&config)?;
        assert_eq!(
            recover_all_forward_renames(&mut reopened, &mut FixedClock::default())?,
            RenameStartupRecoveryReport {
                recovered: 0,
                cancelled: 0,
                rolled_back: 1,
                attention_required: 0,
            }
        );
        assert_eq!(fs::read(source)?, original);
        assert!(reopened.load_unresolved_rename_operations()?.is_empty());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rollback_never_overwrites_a_third_party_source_and_can_resolve_a_target_conflict()
    -> Result<(), Box<dyn std::error::Error>> {
        let conflicted_directory = tempfile::tempdir()?;
        let (mut conflicted_store, _config, conflicted_operation) =
            journal_fixture(conflicted_directory.path(), &[("before.png", "after.png")])?;
        let conflicted_entry = &conflicted_operation.entries()[0];
        let source = conflicted_entry.source_path().to_path_buf()?;
        let staging = conflicted_entry.staging_path().to_path_buf()?;
        let target = conflicted_entry.target_path().to_path_buf()?;
        let original = fs::read(&source)?;
        let mut forward_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Published,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut conflicted_store,
                &conflicted_operation,
                &mut FixedClock::default(),
                &mut forward_hook,
            )
            .is_err()
        );
        fs::write(&source, b"third-party")?;
        assert!(matches!(
            rollback_forward_rename(
                &mut conflicted_store,
                conflicted_operation.operation_id(),
                &mut FixedClock::default(),
            ),
            Err(RenameExecutionError::RollbackConflict)
        ));
        assert_eq!(fs::read(&source)?, b"third-party");
        assert_eq!(fs::read(&staging)?, original);
        assert!(!target.exists());
        assert_eq!(
            conflicted_store.load_unresolved_rename_operations()?[0].state,
            RenameOperationState::NeedsAttention
        );

        let resolvable_directory = tempfile::tempdir()?;
        let (mut resolvable_store, _config, resolvable_operation) =
            journal_fixture(resolvable_directory.path(), &[("before.png", "after.png")])?;
        let resolvable_entry = &resolvable_operation.entries()[0];
        let resolvable_source = resolvable_entry.source_path().to_path_buf()?;
        let resolvable_target = resolvable_entry.target_path().to_path_buf()?;
        let resolvable_original = fs::read(&resolvable_source)?;
        let mut staged_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut resolvable_store,
                &resolvable_operation,
                &mut FixedClock::default(),
                &mut staged_hook,
            )
            .is_err()
        );
        fs::write(&resolvable_target, b"third-party")?;
        assert!(matches!(
            recover_forward_rename(
                &mut resolvable_store,
                resolvable_operation.operation_id(),
                &mut FixedClock::default(),
            ),
            Err(RenameExecutionError::RecoveryConflict)
        ));
        let receipt = rollback_forward_rename(
            &mut resolvable_store,
            resolvable_operation.operation_id(),
            &mut FixedClock::default(),
        )?;
        assert_eq!(receipt.state, RenameOperationState::RolledBack);
        assert_eq!(fs::read(&resolvable_source)?, resolvable_original);
        assert_eq!(fs::read(&resolvable_target)?, b"third-party");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn every_forward_boundary_keeps_one_file_and_a_reopenable_journal()
    -> Result<(), Box<dyn std::error::Error>> {
        let boundaries = [
            ExecutionBoundary::BeforePrepare,
            ExecutionBoundary::AfterPrepare,
            ExecutionBoundary::BeforeOperationCheckpoint(RenameOperationState::Staging),
            ExecutionBoundary::AfterOperationCheckpoint(RenameOperationState::Staging),
            ExecutionBoundary::BeforeMutation {
                phase: MutationPhase::Stage,
                entry_index: 0,
            },
            ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Stage,
                entry_index: 0,
            },
            ExecutionBoundary::BeforeEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            ExecutionBoundary::BeforeOperationCheckpoint(RenameOperationState::Publishing),
            ExecutionBoundary::AfterOperationCheckpoint(RenameOperationState::Publishing),
            ExecutionBoundary::BeforeMutation {
                phase: MutationPhase::Publish,
                entry_index: 0,
            },
            ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Publish,
                entry_index: 0,
            },
            ExecutionBoundary::BeforeEntryCheckpoint {
                state: RenameEntryState::Published,
                entry_index: 0,
            },
            ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Published,
                entry_index: 0,
            },
            ExecutionBoundary::BeforeOperationCheckpoint(RenameOperationState::CatalogPending),
            ExecutionBoundary::AfterOperationCheckpoint(RenameOperationState::CatalogPending),
            ExecutionBoundary::BeforeCatalogCommit,
            ExecutionBoundary::AfterCatalogCommit,
        ];

        for boundary in boundaries {
            let directory = tempfile::tempdir()?;
            let (mut store, config, operation) =
                journal_fixture(directory.path(), &[("before.png", "after.png")])?;
            let entry = &operation.entries()[0];
            let source = entry.source_path().to_path_buf()?;
            let staging = entry.staging_path().to_path_buf()?;
            let target = entry.target_path().to_path_buf()?;
            let original_bytes = fs::read(&source)?;
            let mut clock = FixedClock::default();
            let mut hook = FailAtBoundary {
                target: boundary,
                hit: false,
            };

            assert!(matches!(
                execute_prepared_rename_with_hook(&mut store, &operation, &mut clock, &mut hook,),
                Err(RenameExecutionError::ClockUnavailable)
            ));
            assert!(hook.hit, "fault boundary was not reached: {boundary:?}");
            drop(store);

            let mut reopened = CatalogStore::open(&config)?;
            let unresolved = reopened.load_unresolved_rename_operations()?;
            if matches!(
                boundary,
                ExecutionBoundary::BeforePrepare | ExecutionBoundary::AfterCatalogCommit
            ) {
                assert!(unresolved.is_empty());
            } else {
                assert_eq!(unresolved.len(), 1);
                assert_eq!(unresolved[0].operation_id, operation.operation_id());
            }
            let present = [&source, &staging, &target]
                .into_iter()
                .filter(|path| path.exists())
                .collect::<Vec<_>>();
            assert_eq!(present.len(), 1, "file count changed at {boundary:?}");
            assert_eq!(fs::read(present[0])?, original_bytes);

            if boundary != ExecutionBoundary::BeforePrepare {
                let receipt = recover_forward_rename(
                    &mut reopened,
                    operation.operation_id(),
                    &mut FixedClock::default(),
                )?;
                assert_eq!(receipt.state, RenameOperationState::Completed);
                assert!(!source.exists());
                assert!(!staging.exists());
                assert_eq!(fs::read(&target)?, original_bytes);
                let second = recover_forward_rename(
                    &mut reopened,
                    operation.operation_id(),
                    &mut FixedClock::default(),
                )?;
                assert_eq!(second, receipt);
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn recovery_never_overwrites_a_third_party_target() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let (mut store, config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let entry = &operation.entries()[0];
        let staging = entry.staging_path().to_path_buf()?;
        let target = entry.target_path().to_path_buf()?;
        let original = fs::read(entry.source_path().to_path_buf()?)?;
        let mut hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(&mut store, &operation, &mut FixedClock::default(), &mut hook,)
                .is_err()
        );
        fs::write(&target, b"third-party")?;
        drop(store);

        let mut reopened = CatalogStore::open(&config)?;
        assert!(matches!(
            recover_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock::default(),
            ),
            Err(RenameExecutionError::RecoveryConflict)
        ));
        assert_eq!(fs::read(target)?, b"third-party");
        assert_eq!(fs::read(staging)?, original);
        let unresolved = reopened.load_unresolved_rename_operations()?;
        assert_eq!(unresolved[0].state, RenameOperationState::NeedsAttention);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn startup_recovery_completes_an_interrupted_operation_once() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("before.png");
        let target = directory.path().join("after.png");
        let (mut store, config, operation) =
            journal_fixture(directory.path(), &[("before.png", "after.png")])?;
        let original = fs::read(&source)?;
        let mut hook = FailAtBoundary {
            target: ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Stage,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(&mut store, &operation, &mut FixedClock::default(), &mut hook,)
                .is_err()
        );
        assert!(hook.hit);
        drop(store);

        let mut reopened = CatalogStore::open(&config)?;
        let report = recover_all_forward_renames(&mut reopened, &mut FixedClock::default())?;
        assert_eq!(
            report,
            RenameStartupRecoveryReport {
                recovered: 1,
                cancelled: 0,
                rolled_back: 0,
                attention_required: 0,
            }
        );
        assert_eq!(fs::read(target)?, original);
        assert!(!source.exists());
        assert!(reopened.load_unresolved_rename_operations()?.is_empty());
        assert_eq!(
            recover_all_forward_renames(&mut reopened, &mut FixedClock::default())?,
            RenameStartupRecoveryReport::default()
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn startup_recovery_counts_safe_cancellation_and_attention_without_guessing()
    -> Result<(), Box<dyn std::error::Error>> {
        let cancelled_directory = tempfile::tempdir()?;
        let (mut cancelled_store, _config, cancelled_operation) =
            journal_fixture(cancelled_directory.path(), &[("before.png", "after.png")])?;
        cancelled_store.prepare_rename_operation(&cancelled_operation)?;
        fs::remove_file(cancelled_directory.path().join("before.png"))?;

        let cancelled_report = recover_all_forward_renames(&mut cancelled_store, &mut FixedClock::default())?;
        assert_eq!(cancelled_report.recovered, 0);
        assert_eq!(cancelled_report.cancelled, 1);
        assert_eq!(cancelled_report.attention_required, 0);
        assert!(cancelled_store.load_unresolved_rename_operations()?.is_empty());

        let attention_directory = tempfile::tempdir()?;
        let (mut attention_store, _config, attention_operation) =
            journal_fixture(attention_directory.path(), &[("before.png", "after.png")])?;
        let mut hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut attention_store,
                &attention_operation,
                &mut FixedClock::default(),
                &mut hook,
            )
            .is_err()
        );
        fs::write(attention_directory.path().join("after.png"), b"third-party")?;

        let attention_report = recover_all_forward_renames(&mut attention_store, &mut FixedClock::default())?;
        assert_eq!(attention_report.recovered, 0);
        assert_eq!(attention_report.cancelled, 0);
        assert_eq!(attention_report.attention_required, 1);
        let unresolved = attention_store.load_unresolved_rename_operations()?;
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].state, RenameOperationState::NeedsAttention);
        assert_eq!(
            fs::read(attention_directory.path().join("after.png"))?,
            b"third-party"
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn startup_recovery_continues_across_independent_roots_after_a_fenced_conflict()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let conflicted_root = directory.path().join("conflicted");
        let recoverable_root = directory.path().join("recoverable");
        fs::create_dir(&conflicted_root)?;
        fs::create_dir(&recoverable_root)?;
        write_png(&conflicted_root.join("before.png"), 1)?;
        write_png(&recoverable_root.join("before.png"), 2)?;
        let config = CatalogStoreConfig {
            database_path: directory.path().join("catalog.sqlite3"),
            enable_wal: false,
            enable_fts5: true,
        };
        let mut store = CatalogStore::open(&config)?;
        let conflicted =
            single_entry_operation_in_store(&mut store, &conflicted_root, "before.png", "after.png", 1)?;
        let recoverable =
            single_entry_operation_in_store(&mut store, &recoverable_root, "before.png", "after.png", 2)?;

        let mut conflicted_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut store,
                &conflicted,
                &mut FixedClock::default(),
                &mut conflicted_hook,
            )
            .is_err()
        );
        fs::write(conflicted_root.join("after.png"), b"third-party")?;

        let mut recoverable_hook = FailAtBoundary {
            target: ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Stage,
                entry_index: 0,
            },
            hit: false,
        };
        assert!(
            execute_prepared_rename_with_hook(
                &mut store,
                &recoverable,
                &mut FixedClock::default(),
                &mut recoverable_hook,
            )
            .is_err()
        );

        let report = recover_all_forward_renames(&mut store, &mut FixedClock::default())?;
        assert_eq!(
            report,
            RenameStartupRecoveryReport {
                recovered: 1,
                cancelled: 0,
                rolled_back: 0,
                attention_required: 1,
            }
        );
        assert_eq!(fs::read(conflicted_root.join("after.png"))?, b"third-party");
        assert!(recoverable_root.join("after.png").exists());
        let unresolved = store.load_unresolved_rename_operations()?;
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].operation_id, conflicted.operation_id());
        assert_eq!(unresolved[0].state, RenameOperationState::NeedsAttention);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn recovery_completes_a_partially_staged_or_published_swap() -> Result<(), Box<dyn std::error::Error>> {
        let boundaries = [
            ExecutionBoundary::AfterEntryCheckpoint {
                state: RenameEntryState::Staged,
                entry_index: 0,
            },
            ExecutionBoundary::AfterMutation {
                phase: MutationPhase::Publish,
                entry_index: 0,
            },
        ];
        for boundary in boundaries {
            let directory = tempfile::tempdir()?;
            let first = directory.path().join("a.png");
            let second = directory.path().join("b.png");
            let (mut store, config, operation) =
                journal_fixture(directory.path(), &[("a.png", "b.png"), ("b.png", "a.png")])?;
            let first_before = fs::read(&first)?;
            let second_before = fs::read(&second)?;
            let mut hook = FailAtBoundary {
                target: boundary,
                hit: false,
            };
            assert!(
                execute_prepared_rename_with_hook(
                    &mut store,
                    &operation,
                    &mut FixedClock::default(),
                    &mut hook,
                )
                .is_err()
            );
            drop(store);

            let mut reopened = CatalogStore::open(&config)?;
            recover_forward_rename(
                &mut reopened,
                operation.operation_id(),
                &mut FixedClock::default(),
            )?;
            assert_eq!(fs::read(&first)?, second_before);
            assert_eq!(fs::read(&second)?, first_before);
            assert!(operation.entries().iter().all(|entry| {
                entry
                    .staging_path()
                    .to_path_buf()
                    .is_ok_and(|path| !path.exists())
            }));
        }
        Ok(())
    }

    #[test]
    fn journal_timestamps_never_regress_when_the_wall_clock_moves_backwards()
    -> Result<(), Box<dyn std::error::Error>> {
        struct BackwardsClock(i64);
        impl JournalClock for BackwardsClock {
            fn now_ms(&mut self) -> Result<i64, RenameExecutionError> {
                self.0 -= 1;
                Ok(self.0)
            }
        }

        let mut clock = BackwardsClock(50);
        let mut timestamp = MonotonicTimestamp::new(100);
        assert_eq!(timestamp.next(&mut clock)?, 100);
        assert_eq!(timestamp.next(&mut clock)?, 100);
        Ok(())
    }
}
