use std::collections::HashSet;

use atlas_native_file_id::NativeFileIdPlatform;
use atlas_native_path_key::{NativePathKey, NativePathKind, NativePathPlatform};
use thiserror::Error;
use uuid::Uuid;

use crate::{
    MAX_RENAME_BATCH_ENTRIES, RenameEntryRoot, RenameFingerprint, RenameOwner, SourceQueryRenameContext,
    TransitionKind,
};

/// Immutable provenance of one durable rename operation.
///
/// `Legacy` is reserved for rows created before schema version 12. Newly prepared operations are
/// always `Forward` or an `Undo` linked to one completed forward parent.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RenameOperationLineage {
    /// Operation persisted before lineage was recorded.
    Legacy,
    /// User-confirmed forward rename.
    Forward,
    /// Exact inverse of one completed forward rename.
    Undo {
        /// Immutable completed forward operation being reversed.
        parent_operation_id: Uuid,
    },
}

impl RenameOperationLineage {
    /// Returns the stable `SQLite` operation-kind code.
    #[must_use]
    pub const fn storage_code(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Forward => "forward",
            Self::Undo { .. } => "undo",
        }
    }

    /// Returns the linked forward operation for Undo.
    #[must_use]
    pub const fn parent_operation_id(self) -> Option<Uuid> {
        match self {
            Self::Legacy | Self::Forward => None,
            Self::Undo { parent_operation_id } => Some(parent_operation_id),
        }
    }

    /// Strictly decodes persisted lineage fields and rejects aliases, nil parents and self-links.
    #[must_use]
    pub fn from_storage_fields(
        operation_id: Uuid,
        operation_kind: &str,
        parent_operation_id: Option<Uuid>,
    ) -> Option<Self> {
        match (operation_kind, parent_operation_id) {
            ("legacy", None) => Some(Self::Legacy),
            ("forward", None) => Some(Self::Forward),
            ("undo", Some(parent_operation_id))
                if !parent_operation_id.is_nil() && parent_operation_id != operation_id =>
            {
                Some(Self::Undo { parent_operation_id })
            }
            _ => None,
        }
    }
}

/// Durable state of one recoverable batch-rename operation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RenameOperationState {
    /// The immutable plan and all recovery evidence have been journaled.
    Prepared,
    /// Entries are moving from their source names to private sibling staging names.
    Staging,
    /// Staged entries are being published at their final names.
    Publishing,
    /// Files are published and the catalogue transaction has not committed yet.
    CatalogPending,
    /// A pre-catalogue operation is restoring its original names.
    RollingBack,
    /// Filesystem and catalogue updates completed atomically at the catalogue boundary.
    Completed,
    /// Every mutated entry was restored to its original name.
    RolledBack,
    /// The operation was cancelled before the first filesystem mutation.
    Cancelled,
    /// Recovery evidence is contradictory and requires explicit intervention.
    NeedsAttention,
}

impl RenameOperationState {
    /// All operation states persisted by schema version 11.
    pub const ALL: [Self; 9] = [
        Self::Prepared,
        Self::Staging,
        Self::Publishing,
        Self::CatalogPending,
        Self::RollingBack,
        Self::Completed,
        Self::RolledBack,
        Self::Cancelled,
        Self::NeedsAttention,
    ];

    /// Returns the stable `SQLite` representation.
    #[must_use]
    pub const fn storage_code(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Staging => "staging",
            Self::Publishing => "publishing",
            Self::CatalogPending => "catalog_pending",
            Self::RollingBack => "rolling_back",
            Self::Completed => "completed",
            Self::RolledBack => "rolled_back",
            Self::Cancelled => "cancelled",
            Self::NeedsAttention => "needs_attention",
        }
    }

    /// Parses the stable `SQLite` representation without accepting aliases.
    #[must_use]
    pub fn from_storage_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.storage_code() == code)
    }

    /// Returns whether no automatic work remains in this state.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::RolledBack | Self::Cancelled)
    }

    /// Returns whether `next` is a valid durable state transition.
    ///
    /// Rewriting the same state is permitted so recovery can checkpoint metadata
    /// idempotently without weakening the transition graph.
    #[must_use]
    pub const fn can_transition_to(self, next: Self) -> bool {
        use RenameOperationState::{
            Cancelled, CatalogPending, Completed, NeedsAttention, Prepared, Publishing, RolledBack,
            RollingBack, Staging,
        };
        self as u8 == next as u8
            || matches!(
                (self, next),
                (Prepared, Staging | Cancelled)
                    | (Staging, Publishing | RollingBack | NeedsAttention)
                    | (Publishing, CatalogPending | RollingBack | NeedsAttention)
                    | (CatalogPending, Completed | RollingBack | NeedsAttention)
                    | (RollingBack, RolledBack | NeedsAttention)
                    | (NeedsAttention, RollingBack)
            )
    }
}

/// Durable state of one entry inside a recoverable batch rename.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RenameEntryState {
    /// The source, target, staging path and source fingerprint are journaled.
    Planned,
    /// The source was moved to its private sibling staging path.
    Staged,
    /// The staging path was published at the final target.
    Published,
    /// The catalogue location was updated in the commit transaction.
    Catalogued,
    /// The entry is being restored to its source path.
    RollingBack,
    /// Filesystem and catalogue state agree on the target path.
    Completed,
    /// The entry was restored to its source path.
    RolledBack,
    /// The entry was cancelled before mutation.
    Cancelled,
    /// Recovery evidence is contradictory and requires explicit intervention.
    NeedsAttention,
}

impl RenameEntryState {
    /// All entry states persisted by schema version 11.
    pub const ALL: [Self; 9] = [
        Self::Planned,
        Self::Staged,
        Self::Published,
        Self::Catalogued,
        Self::RollingBack,
        Self::Completed,
        Self::RolledBack,
        Self::Cancelled,
        Self::NeedsAttention,
    ];

    /// Returns the stable `SQLite` representation.
    #[must_use]
    pub const fn storage_code(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Staged => "staged",
            Self::Published => "published",
            Self::Catalogued => "catalogued",
            Self::RollingBack => "rolling_back",
            Self::Completed => "completed",
            Self::RolledBack => "rolled_back",
            Self::Cancelled => "cancelled",
            Self::NeedsAttention => "needs_attention",
        }
    }

    /// Parses the stable `SQLite` representation without accepting aliases.
    #[must_use]
    pub fn from_storage_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.storage_code() == code)
    }

    /// Returns whether no automatic work remains in this state.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::RolledBack | Self::Cancelled)
    }

    /// Returns whether `next` is a valid durable state transition.
    ///
    /// Rewriting the same state is permitted for idempotent recovery checkpoints.
    #[must_use]
    pub const fn can_transition_to(self, next: Self) -> bool {
        use RenameEntryState::{
            Cancelled, Catalogued, Completed, NeedsAttention, Planned, Published, RolledBack, RollingBack,
            Staged,
        };
        self as u8 == next as u8
            || matches!(
                (self, next),
                (Planned, Staged | Cancelled)
                    | (Staged, Published | RollingBack | NeedsAttention)
                    | (Published, Catalogued | RollingBack | NeedsAttention)
                    | (Catalogued, Completed | NeedsAttention)
                    | (RollingBack, RolledBack | NeedsAttention)
                    | (NeedsAttention, RollingBack)
            )
    }
}

/// One immutable entry ready to be inserted in the durable rename journal.
///
/// This type intentionally does not implement `Debug` or Serde: exact native paths are local
/// capabilities and must not leak into logs or frontend IPC.
#[derive(Clone, Eq, PartialEq)]
pub struct PreparedRenameEntry {
    asset_id: Uuid,
    location_id: Uuid,
    source_path: NativePathKey,
    target_path: NativePathKey,
    staging_path: NativePathKey,
    source_fingerprint: RenameFingerprint,
    transition_kind: TransitionKind,
    depends_on_location_id: Option<Uuid>,
    cycle_ordinal: Option<usize>,
    publish_order: usize,
}

impl PreparedRenameEntry {
    /// Creates one journal entry. Cross-entry invariants are checked by
    /// [`PreparedRenameOperation::new`].
    #[allow(
        clippy::too_many_arguments,
        reason = "every argument is immutable recovery evidence"
    )]
    #[must_use]
    pub const fn new(
        asset_id: Uuid,
        location_id: Uuid,
        source_path: NativePathKey,
        target_path: NativePathKey,
        staging_path: NativePathKey,
        source_fingerprint: RenameFingerprint,
        transition_kind: TransitionKind,
        depends_on_location_id: Option<Uuid>,
        cycle_ordinal: Option<usize>,
        publish_order: usize,
    ) -> Self {
        Self {
            asset_id,
            location_id,
            source_path,
            target_path,
            staging_path,
            source_fingerprint,
            transition_kind,
            depends_on_location_id,
            cycle_ordinal,
            publish_order,
        }
    }

    /// Returns the persistent asset identity.
    #[must_use]
    pub const fn asset_id(&self) -> Uuid {
        self.asset_id
    }

    /// Returns the persistent location identity.
    #[must_use]
    pub const fn location_id(&self) -> Uuid {
        self.location_id
    }

    /// Returns the exact source path key.
    #[must_use]
    pub const fn source_path(&self) -> &NativePathKey {
        &self.source_path
    }

    /// Returns the exact target path key.
    #[must_use]
    pub const fn target_path(&self) -> &NativePathKey {
        &self.target_path
    }

    /// Returns the private sibling staging path key.
    #[must_use]
    pub const fn staging_path(&self) -> &NativePathKey {
        &self.staging_path
    }

    /// Returns the source identity fence.
    #[must_use]
    pub const fn source_fingerprint(&self) -> &RenameFingerprint {
        &self.source_fingerprint
    }

    /// Returns the native transition classification.
    #[must_use]
    pub const fn transition_kind(&self) -> TransitionKind {
        self.transition_kind
    }

    /// Returns the selected location that currently occupies this target, when any.
    #[must_use]
    pub const fn depends_on_location_id(&self) -> Option<Uuid> {
        self.depends_on_location_id
    }

    /// Returns the stable cycle ordinal, when the entry belongs to a cycle.
    #[must_use]
    pub const fn cycle_ordinal(&self) -> Option<usize> {
        self.cycle_ordinal
    }

    /// Returns the dependency-safe publication order.
    #[must_use]
    pub const fn publish_order(&self) -> usize {
        self.publish_order
    }
}

/// An immutable, validated rename operation ready for an atomic journal insert.
///
/// Exact path keys remain private to Rust and are deliberately not serializable or printable.
#[derive(Clone, Eq, PartialEq)]
pub struct PreparedRenameOperation {
    operation_id: Uuid,
    root_id: Uuid,
    lineage: RenameOperationLineage,
    plan_hash: [u8; 32],
    analysis_hash: [u8; 32],
    created_at_ms: i64,
    entries: Box<[PreparedRenameEntry]>,
    source_query: Option<SourceQueryRenameContext>,
    entry_roots: Box<[RenameEntryRoot]>,
}

impl PreparedRenameOperation {
    /// Validates and creates one operation for durable preparation.
    ///
    /// # Errors
    ///
    /// Returns [`RenameJournalError`] when the batch is empty or too large, contains duplicate
    /// identities/paths/orders, references an unknown dependency, or does not use current-platform
    /// absolute sibling paths with matching native file identities.
    pub fn new(
        operation_id: Uuid,
        root_id: Uuid,
        plan_hash: [u8; 32],
        analysis_hash: [u8; 32],
        created_at_ms: i64,
        entries: Vec<PreparedRenameEntry>,
    ) -> Result<Self, RenameJournalError> {
        if created_at_ms < 0 {
            return Err(RenameJournalError::InvalidTimestamp);
        }
        if operation_id.is_nil() || root_id.is_nil() {
            return Err(RenameJournalError::InvalidPersistentIdentity);
        }
        if entries.is_empty() {
            return Err(RenameJournalError::EmptyBatch);
        }
        if entries.len() > MAX_RENAME_BATCH_ENTRIES {
            return Err(RenameJournalError::BatchTooLarge);
        }

        let location_ids = entries
            .iter()
            .map(PreparedRenameEntry::location_id)
            .collect::<HashSet<_>>();
        if location_ids.len() != entries.len() {
            return Err(RenameJournalError::DuplicateLocation);
        }
        let mut sources = HashSet::with_capacity(entries.len());
        let mut targets = HashSet::with_capacity(entries.len());
        let mut staging = HashSet::with_capacity(entries.len());
        let mut publish_orders = HashSet::with_capacity(entries.len());

        for entry in &entries {
            if entry.asset_id.is_nil()
                || entry.location_id.is_nil()
                || entry
                    .depends_on_location_id
                    .is_some_and(|dependency| dependency.is_nil())
            {
                return Err(RenameJournalError::InvalidPersistentIdentity);
            }
            validate_entry(entry)?;
            if !sources.insert(entry.source_path.clone()) {
                return Err(RenameJournalError::DuplicateSource);
            }
            if !targets.insert(entry.target_path.clone()) {
                return Err(RenameJournalError::DuplicateTarget);
            }
            if !staging.insert(entry.staging_path.clone()) {
                return Err(RenameJournalError::DuplicateStaging);
            }
            if !publish_orders.insert(entry.publish_order) || entry.publish_order >= entries.len() {
                return Err(RenameJournalError::InvalidPublishOrder);
            }
            if entry
                .cycle_ordinal
                .is_some_and(|ordinal| ordinal >= entries.len())
            {
                return Err(RenameJournalError::InvalidCycleOrdinal);
            }
            if entry
                .depends_on_location_id
                .is_some_and(|dependency| !location_ids.contains(&dependency))
            {
                return Err(RenameJournalError::UnknownDependency);
            }
        }
        if staging
            .iter()
            .any(|path| sources.contains(path) || targets.contains(path))
        {
            return Err(RenameJournalError::StagingCollision);
        }

        Ok(Self {
            operation_id,
            root_id,
            lineage: RenameOperationLineage::Forward,
            plan_hash,
            analysis_hash,
            created_at_ms,
            entries: entries.into_boxed_slice(),
            source_query: None,
            entry_roots: Box::new([]),
        })
    }

    /// Returns the durable operation identifier.
    #[must_use]
    pub const fn operation_id(&self) -> Uuid {
        self.operation_id
    }

    /// Returns the actual root anchor retained by the legacy journal body.
    /// Aggregate consumers must use [`Self::owner`] for semantic ownership.
    #[must_use]
    pub const fn root_id(&self) -> Uuid {
        self.root_id
    }

    /// Returns the explicit semantic owner, without disguising a query as a root.
    #[must_use]
    pub const fn owner(&self) -> RenameOwner {
        match self.source_query {
            Some(context) => RenameOwner::SourceQuery(context),
            None => RenameOwner::Root(self.root_id),
        }
    }

    /// Binds the complete physical batch to an aggregate and every entry's actual root.
    ///
    /// # Errors
    /// Rejects nil, duplicate, missing or extra bindings and a repeated owner assignment.
    pub fn with_source_query(
        mut self,
        context: SourceQueryRenameContext,
        roots: Vec<RenameEntryRoot>,
    ) -> Result<Self, RenameJournalError> {
        if context.query_id.is_nil()
            || context.expected_revision > 9_223_372_036_854_775_807
            || self.source_query.is_some()
            || roots.len() != self.entries.len()
            || roots
                .iter()
                .any(|root| root.location_id.is_nil() || root.root_id.is_nil())
        {
            return Err(RenameJournalError::InvalidPersistentIdentity);
        }
        let mut bindings = roots
            .into_iter()
            .map(|root| (root.location_id, root.root_id))
            .collect::<std::collections::HashMap<_, _>>();
        if bindings.len() != self.entries.len() {
            return Err(RenameJournalError::DuplicateLocation);
        }
        let mut ordered = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let root_id = bindings
                .remove(&entry.location_id)
                .ok_or(RenameJournalError::InvalidPersistentIdentity)?;
            ordered.push(RenameEntryRoot {
                location_id: entry.location_id,
                root_id,
            });
        }
        self.root_id = ordered[0].root_id;
        self.entry_roots = ordered.into_boxed_slice();
        self.source_query = Some(context);
        Ok(self)
    }

    /// Returns the actual root frozen for one selected location.
    #[must_use]
    pub fn entry_root(&self, location_id: Uuid) -> Option<Uuid> {
        if self.source_query.is_none() {
            return self
                .entries
                .iter()
                .any(|entry| entry.location_id == location_id)
                .then_some(self.root_id);
        }
        self.entry_roots
            .iter()
            .find(|root| root.location_id == location_id)
            .map(|root| root.root_id)
    }

    /// Marks this newly prepared forward operation as the inverse of one completed forward parent.
    ///
    /// # Errors
    ///
    /// Returns [`RenameJournalError::InvalidUndoParentIdentity`] for a nil/self parent or when the
    /// operation already carries Undo lineage.
    pub fn with_undo_parent(mut self, parent_operation_id: Uuid) -> Result<Self, RenameJournalError> {
        if parent_operation_id.is_nil()
            || parent_operation_id == self.operation_id
            || self.lineage != RenameOperationLineage::Forward
        {
            return Err(RenameJournalError::InvalidUndoParentIdentity);
        }
        self.lineage = RenameOperationLineage::Undo { parent_operation_id };
        Ok(self)
    }

    /// Returns immutable operation provenance.
    #[must_use]
    pub const fn lineage(&self) -> RenameOperationLineage {
        self.lineage
    }

    /// Returns the confirmed plan hash.
    #[must_use]
    pub const fn plan_hash(&self) -> [u8; 32] {
        self.plan_hash
    }

    /// Returns the native collision-analysis hash.
    #[must_use]
    pub const fn analysis_hash(&self) -> [u8; 32] {
        self.analysis_hash
    }

    /// Returns the creation timestamp in Unix milliseconds.
    #[must_use]
    pub const fn created_at_ms(&self) -> i64 {
        self.created_at_ms
    }

    /// Returns entries in their immutable journal order.
    #[must_use]
    pub fn entries(&self) -> &[PreparedRenameEntry] {
        &self.entries
    }
}

/// A fail-closed journal validation error that never embeds native path contents.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum RenameJournalError {
    /// The operation contains no filesystem mutation.
    #[error("rename journal batch is empty")]
    EmptyBatch,
    /// The operation exceeds the global hard cap.
    #[error("rename journal batch exceeds its entry limit")]
    BatchTooLarge,
    /// A persisted timestamp is outside the accepted range.
    #[error("rename journal timestamp is invalid")]
    InvalidTimestamp,
    /// A durable UUID is nil and therefore cannot identify a real operation, root, asset or location.
    #[error("rename journal persistent identity is invalid")]
    InvalidPersistentIdentity,
    /// Undo lineage has a nil/self parent or attempts to replace existing lineage.
    #[error("rename undo parent identity is invalid")]
    InvalidUndoParentIdentity,
    /// Two entries reference the same persistent location.
    #[error("rename journal contains a duplicate location")]
    DuplicateLocation,
    /// Two entries share the same source path.
    #[error("rename journal contains a duplicate source")]
    DuplicateSource,
    /// Two entries share the same target path.
    #[error("rename journal contains a duplicate target")]
    DuplicateTarget,
    /// Two entries share the same private staging path.
    #[error("rename journal contains a duplicate staging path")]
    DuplicateStaging,
    /// A staging capability aliases a source or final target in the same operation.
    #[error("rename journal staging path collides with a source or target")]
    StagingCollision,
    /// Publication ordinals are not a permutation of the entry range.
    #[error("rename journal publish order is invalid")]
    InvalidPublishOrder,
    /// A cycle ordinal exceeds the operation bounds.
    #[error("rename journal cycle ordinal is invalid")]
    InvalidCycleOrdinal,
    /// A dependency points outside the operation.
    #[error("rename journal dependency is not part of the operation")]
    UnknownDependency,
    /// An entry contains an unchanged transition.
    #[error("rename journal entry does not change its path")]
    UnchangedEntry,
    /// A source, target, or staging path is not a current-platform absolute path.
    #[error("rename journal contains an invalid native path")]
    InvalidPath,
    /// The source, target, and staging paths do not share one parent directory.
    #[error("rename journal paths are not sibling entries")]
    DifferentParent,
    /// Native path and file identity evidence came from different platforms.
    #[error("rename journal native identity platform is inconsistent")]
    InconsistentIdentityPlatform,
    /// A durable operation transition is not allowed by the state graph.
    #[error("rename operation state transition is invalid")]
    InvalidOperationTransition,
    /// A durable entry transition is not allowed by the state graph.
    #[error("rename entry state transition is invalid")]
    InvalidEntryTransition,
    /// Publication must persist the exact post-operation identity in the same checkpoint.
    #[error("rename publication checkpoint is missing its post-operation fingerprint")]
    MissingPostFingerprint,
    /// A sibling rename changed file identity or content evidence unexpectedly.
    #[error("rename publication changed the source fingerprint")]
    PostFingerprintChanged,
}

fn validate_entry(entry: &PreparedRenameEntry) -> Result<(), RenameJournalError> {
    if entry.transition_kind == TransitionKind::Unchanged {
        return Err(RenameJournalError::UnchangedEntry);
    }
    let paths = [&entry.source_path, &entry.target_path, &entry.staging_path];
    let platform = entry.source_path.platform();
    if paths
        .iter()
        .any(|path| path.kind() != NativePathKind::Absolute || path.platform() != platform)
    {
        return Err(RenameJournalError::InvalidPath);
    }
    let expected_file_platform = match platform {
        NativePathPlatform::Unix => NativeFileIdPlatform::Unix,
        NativePathPlatform::Windows => NativeFileIdPlatform::Windows,
    };
    if entry.source_fingerprint.file_id().platform() != expected_file_platform {
        return Err(RenameJournalError::InconsistentIdentityPlatform);
    }
    if entry.source_path == entry.target_path
        || entry.source_path == entry.staging_path
        || entry.target_path == entry.staging_path
    {
        return Err(RenameJournalError::InvalidPath);
    }
    let decoded = paths
        .map(NativePathKey::to_path_buf)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| RenameJournalError::InvalidPath)?;
    let Some(parent) = decoded[0].parent() else {
        return Err(RenameJournalError::DifferentParent);
    };
    if decoded[1..].iter().any(|path| path.parent() != Some(parent)) {
        return Err(RenameJournalError::DifferentParent);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::{PreparedRenameEntry, PreparedRenameOperation, RenameJournalError};
    use super::{RenameEntryState, RenameOperationLineage, RenameOperationState};

    #[cfg(unix)]
    fn prepared_entry(
        location_id: uuid::Uuid,
        target_name: &str,
        staging_name: &str,
        publish_order: usize,
    ) -> Result<PreparedRenameEntry, Box<dyn std::error::Error>> {
        use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
        use atlas_native_path_key::NativePathKey;

        use crate::{NativeTimestamp, RenameFingerprint, TransitionKind};

        let fingerprint = RenameFingerprint::new(
            NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 2 })?,
            42,
            NativeTimestamp::new(7, 8).ok_or("test timestamp should be valid")?,
        );
        let source_path = format!("/tmp/source-{location_id}.png");
        Ok(PreparedRenameEntry::new(
            uuid::Uuid::new_v4(),
            location_id,
            NativePathKey::from_absolute_path(std::path::Path::new(&source_path))?,
            NativePathKey::from_absolute_path(std::path::Path::new(target_name))?,
            NativePathKey::from_absolute_path(std::path::Path::new(staging_name))?,
            fingerprint,
            TransitionKind::Rename,
            None,
            None,
            publish_order,
        ))
    }

    #[cfg(unix)]
    #[test]
    fn source_owner_requires_complete_unique_real_root_bindings() -> Result<(), Box<dyn std::error::Error>> {
        use crate::{RenameEntryRoot, RenameOwner, SourceQueryRenameContext};
        use uuid::Uuid;
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let operation = PreparedRenameOperation::new(
            Uuid::new_v4(),
            a,
            [1; 32],
            [2; 32],
            1,
            vec![
                prepared_entry(first, "/tmp/a.png", "/tmp/.stage-a", 0)?,
                prepared_entry(second, "/tmp/b.png", "/tmp/.stage-b", 1)?,
            ],
        )?;
        let context = SourceQueryRenameContext {
            query_id: Uuid::new_v4(),
            expected_revision: 2,
        };
        let roots = vec![
            RenameEntryRoot {
                location_id: second,
                root_id: b,
            },
            RenameEntryRoot {
                location_id: first,
                root_id: a,
            },
        ];
        let scoped = operation.clone().with_source_query(context, roots.clone())?;
        assert_eq!(scoped.owner(), RenameOwner::SourceQuery(context));
        assert_eq!(scoped.root_id(), a);
        assert_eq!(scoped.entry_root(second), Some(b));
        assert_eq!(scoped.entry_root(Uuid::new_v4()), None);
        assert!(scoped.with_source_query(context, roots.clone()).is_err());
        assert!(
            operation
                .clone()
                .with_source_query(context, roots[..1].to_vec())
                .is_err()
        );
        assert!(
            operation
                .clone()
                .with_source_query(context, vec![roots[0], roots[0]])
                .is_err()
        );
        assert!(
            operation
                .clone()
                .with_source_query(
                    SourceQueryRenameContext {
                        query_id: Uuid::nil(),
                        ..context
                    },
                    roots.clone()
                )
                .is_err()
        );
        assert!(
            operation
                .with_source_query(
                    SourceQueryRenameContext {
                        expected_revision: u64::MAX,
                        ..context
                    },
                    roots
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn operation_transition_graph_is_fail_closed() {
        use RenameOperationState::{
            Cancelled, CatalogPending, Completed, NeedsAttention, Prepared, Publishing, RolledBack,
            RollingBack, Staging,
        };

        assert!(Prepared.can_transition_to(Staging));
        assert!(Prepared.can_transition_to(Cancelled));
        assert!(Staging.can_transition_to(Publishing));
        assert!(Publishing.can_transition_to(CatalogPending));
        assert!(CatalogPending.can_transition_to(Completed));
        assert!(CatalogPending.can_transition_to(RollingBack));
        assert!(RollingBack.can_transition_to(RolledBack));
        assert!(NeedsAttention.can_transition_to(RollingBack));
        assert!(!Prepared.can_transition_to(Completed));
        assert!(!Completed.can_transition_to(Prepared));
        assert!(!RolledBack.can_transition_to(Staging));
        assert!(Completed.is_terminal());
        assert!(!NeedsAttention.is_terminal());
    }

    #[test]
    fn entry_transition_graph_is_fail_closed() {
        use RenameEntryState::{
            Cancelled, Catalogued, Completed, NeedsAttention, Planned, Published, RolledBack, RollingBack,
            Staged,
        };

        assert!(Planned.can_transition_to(Staged));
        assert!(Planned.can_transition_to(Cancelled));
        assert!(Staged.can_transition_to(Published));
        assert!(Published.can_transition_to(Catalogued));
        assert!(Catalogued.can_transition_to(Completed));
        assert!(Published.can_transition_to(RollingBack));
        assert!(RollingBack.can_transition_to(RolledBack));
        assert!(NeedsAttention.can_transition_to(RollingBack));
        assert!(!Planned.can_transition_to(Completed));
        assert!(!Completed.can_transition_to(Planned));
        assert!(!RolledBack.can_transition_to(Staged));
        assert!(Completed.is_terminal());
        assert!(!NeedsAttention.is_terminal());
    }

    #[test]
    fn storage_codes_are_unique_and_stable() {
        let mut operation_codes = RenameOperationState::ALL
            .map(RenameOperationState::storage_code)
            .to_vec();
        operation_codes.sort_unstable();
        operation_codes.dedup();
        assert_eq!(operation_codes.len(), RenameOperationState::ALL.len());

        let mut entry_codes = RenameEntryState::ALL.map(RenameEntryState::storage_code).to_vec();
        entry_codes.sort_unstable();
        entry_codes.dedup();
        assert_eq!(entry_codes.len(), RenameEntryState::ALL.len());
        for state in RenameOperationState::ALL {
            assert_eq!(
                RenameOperationState::from_storage_code(state.storage_code()),
                Some(state)
            );
        }
        for state in RenameEntryState::ALL {
            assert_eq!(
                RenameEntryState::from_storage_code(state.storage_code()),
                Some(state)
            );
        }
        assert_eq!(RenameOperationState::from_storage_code("PREPARED"), None);
        assert_eq!(RenameEntryState::from_storage_code("unknown"), None);

        let operation_id = uuid::Uuid::from_u128(1);
        let parent_operation_id = uuid::Uuid::from_u128(2);
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "legacy", None),
            Some(RenameOperationLineage::Legacy)
        );
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "forward", None),
            Some(RenameOperationLineage::Forward)
        );
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "undo", Some(parent_operation_id),),
            Some(RenameOperationLineage::Undo { parent_operation_id })
        );
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "undo", None),
            None
        );
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "undo", Some(operation_id)),
            None
        );
        assert_eq!(
            RenameOperationLineage::from_storage_fields(operation_id, "FORWARD", None),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn prepared_operation_validates_sibling_paths_orders_and_dependencies()
    -> Result<(), Box<dyn std::error::Error>> {
        let first_id = uuid::Uuid::new_v4();
        let second_id = uuid::Uuid::new_v4();
        let valid = PreparedRenameOperation::new(
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![prepared_entry(first_id, "/tmp/target.png", "/tmp/.stage", 0)?],
        );
        assert!(valid.is_ok());

        let duplicate_order = PreparedRenameOperation::new(
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![
                prepared_entry(first_id, "/tmp/first.png", "/tmp/.stage-1", 0)?,
                prepared_entry(second_id, "/tmp/second.png", "/tmp/.stage-2", 0)?,
            ],
        );
        assert!(matches!(
            duplicate_order,
            Err(RenameJournalError::InvalidPublishOrder)
        ));

        let different_parent = PreparedRenameOperation::new(
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![prepared_entry(
                first_id,
                "/tmp/other/target.png",
                "/tmp/.stage",
                0,
            )?],
        );
        assert!(matches!(
            different_parent,
            Err(RenameJournalError::DifferentParent)
        ));

        let mut dependency = prepared_entry(first_id, "/tmp/target.png", "/tmp/.stage", 0)?;
        dependency.depends_on_location_id = Some(second_id);
        let unknown_dependency = PreparedRenameOperation::new(
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![dependency],
        );
        assert!(matches!(
            unknown_dependency,
            Err(RenameJournalError::UnknownDependency)
        ));

        let staging_collision = PreparedRenameOperation::new(
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![
                prepared_entry(first_id, "/tmp/first.png", "/tmp/second.png", 0)?,
                prepared_entry(second_id, "/tmp/second.png", "/tmp/.stage-2", 1)?,
            ],
        );
        assert!(matches!(
            staging_collision,
            Err(RenameJournalError::StagingCollision)
        ));

        let nil_operation = PreparedRenameOperation::new(
            uuid::Uuid::nil(),
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![prepared_entry(first_id, "/tmp/target.png", "/tmp/.stage", 0)?],
        );
        assert!(matches!(
            nil_operation,
            Err(RenameJournalError::InvalidPersistentIdentity)
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn prepared_operations_default_to_forward_and_validate_undo_parent()
    -> Result<(), Box<dyn std::error::Error>> {
        let operation_id = uuid::Uuid::new_v4();
        let parent_operation_id = uuid::Uuid::new_v4();
        let operation = PreparedRenameOperation::new(
            operation_id,
            uuid::Uuid::new_v4(),
            [1; 32],
            [2; 32],
            10,
            vec![prepared_entry(
                uuid::Uuid::new_v4(),
                "/tmp/target.png",
                "/tmp/.stage",
                0,
            )?],
        )?;
        assert_eq!(operation.lineage(), RenameOperationLineage::Forward);
        assert!(matches!(
            operation.clone().with_undo_parent(uuid::Uuid::nil()),
            Err(RenameJournalError::InvalidUndoParentIdentity)
        ));
        assert!(matches!(
            operation.clone().with_undo_parent(operation_id),
            Err(RenameJournalError::InvalidUndoParentIdentity)
        ));

        let undo = operation.with_undo_parent(parent_operation_id)?;
        assert_eq!(
            undo.lineage(),
            RenameOperationLineage::Undo { parent_operation_id }
        );
        assert!(matches!(
            undo.with_undo_parent(uuid::Uuid::new_v4()),
            Err(RenameJournalError::InvalidUndoParentIdentity)
        ));
        Ok(())
    }
}
