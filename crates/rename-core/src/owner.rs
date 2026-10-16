//! Explicit ownership and frozen root identities of recoverable rename operations.

use uuid::Uuid;

/// Captured aggregate context, distinct from every physical catalogue root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceQueryRenameContext {
    /// Persistent query identity.
    pub query_id: Uuid,
    /// Revision confirmed by the caller before durable preparation.
    pub expected_revision: u64,
}

/// Semantic owner of one complete rename operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenameOwner {
    /// Existing single-root operation.
    Root(Uuid),
    /// One aggregate operation over physical entries from several roots.
    SourceQuery(SourceQueryRenameContext),
}

/// Actual root of one frozen physical entry; no query UUID belongs in this binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenameEntryRoot {
    /// Stable catalogue location identity.
    pub location_id: Uuid,
    /// Actual catalogue root owning the location.
    pub root_id: Uuid,
}
