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

#[cfg(test)]
mod tests {
    use super::{RenameEntryState, RenameOperationState};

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
    }
}
