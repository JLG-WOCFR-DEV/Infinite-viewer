//! The photo catalogue: one `SQLite` database, opened by [`CatalogStore`].
//!
//! The crate root holds the store, its configuration and its error type. Every other module adds one domain
//! to the store as `impl CatalogStore` blocks next to the records it reads and writes: `schema` (opening,
//! migrations, integrity), `assets`, `scan`, `browse`, `search`, `collections`, `geometry`, `cache`,
//! `file_type`, `rename`, the `board_*` modules, `canvas`, `viewer_session` and the `trash_*` modules. `storage`
//! converts values to and from their `SQLite` representation.

mod assets;
mod board_append;
mod board_documents;
mod board_marquee;
mod board_node_operations;
mod board_operations;
mod board_overview;
mod board_scale;
mod board_selection;
mod board_source_append;
mod board_spatial;
mod board_translation;
mod board_viewport;
mod board_visible_extent;
mod browse;
mod cache;
mod canvas;
mod capture_dates;
mod catalog_lease;
mod collections;
mod file_type;
mod geometry;
mod location_availability;
mod read_only_open;
mod rename;
mod rename_aliases;
mod rename_query_history;
mod rename_scope;
mod scan;
mod schema;
mod search;
mod source_query;
mod source_scope;
mod storage;
mod trash_history;
mod trash_journal;
mod viewer_session;

#[cfg(test)]
mod board_append_sql_probe;
#[cfg(test)]
mod board_source_append_bench;
#[cfg(test)]
mod board_transform_phase_bench;
#[cfg(test)]
mod catalog_open_version_tests;
#[cfg(test)]
mod legacy_board_bench;

pub use assets::{
    AssetClassificationUpdate, AssetLocationRecord, AssetRecord, LibraryRootSummary, RecentLibraryRoot,
    ResolvedNativeLocation, RootRecord,
};
pub use board_append::BoardAppendAsset;
pub use board_documents::{
    BoardAssetNode, BoardAssetNodesPage, BoardCamera, BoardDocument, BoardDocumentsPage, BoardNodeId,
};
pub use board_marquee::{BoardMarqueeMode, BoardMarqueeSelection};
pub use board_node_operations::{
    BoardNode, BoardNodeKind, BoardNodeMutation, BoardNodesPage, BoardTransform, MAX_BOARD_MUTATION_NODES,
};
pub use board_operations::{
    BoardCameraRevision, BoardCommand, BoardHistoryStatus, BoardOperationReceipt, MAX_BOARD_HISTORY_ENTRIES,
    MAX_BOARD_OPERATION_RECEIPTS,
};
pub use board_overview::{BoardOverview, BoardOverviewCell, MAX_BOARD_OVERVIEW_CELLS};
pub use board_scale::BoardScale;
pub use board_selection::{
    BoardRestoredSelection, BoardSelectionSnapshot, BoardSelectionToken, MAX_BOARD_SELECTION_EXCEPTIONS,
};
pub use board_source_append::{BoardSourceSelection, MAX_BOARD_SOURCE_SELECTION};
pub use board_spatial::{
    BoardSpatialBounds, BoardSpatialCursor, BoardSpatialExtent, BoardSpatialPage,
    MAX_BOARD_SPATIAL_CANDIDATES, MAX_BOARD_SPATIAL_NODES,
};
pub use board_viewport::{BoardViewportNode, BoardViewportPage, BoardViewportResource};
pub use board_visible_extent::{BoardFitTarget, MAX_BOARD_FIT_IDS};
pub use browse::{
    BrowseAssetRecord, BrowseClassificationFilter, BrowseFolder, BrowseLayoutAsset, BrowseLocationsPage,
    BrowsePage, BrowseSort, BrowseSortDirection, BrowseSortField,
};
pub use cache::{CacheEntryRecord, PREVIEW_DECODER_PATH_MARK, PREVIEW_DECODER_REVISION};
pub use catalog_lease::{CatalogLease, CatalogLeaseError};
pub use collections::ManualCollectionSummary;
pub use file_type::{
    FileTypeDetectionCandidate, FileTypeDetectionCandidatePage, FileTypeDetectionPublishStatus,
    FileTypePendingGeneration, FileTypePendingGenerationPage, StoredFileTypeDetection,
};
pub use rename::{
    CompletedRenameOperation, RenameJournalEntryRecord, RenameJournalOperationRecord,
    TerminalRenameOperation, UserRenameOperation, UserRenameOperationAction, UserRenameOperationCursor,
    UserRenameOperationsPage,
};
pub use rename_query_history::{SourceQueryRenameCursor, SourceQueryRenameOperationsPage};
pub use scan::{ScanApplySummary, ScanClaim};
pub use search::{SearchBrowseAssetRecord, SearchBrowsePage, SearchBrowseScope, SearchDocument};
pub use source_query::{
    ChosenSource, ChosenSourceBatch, SourceFolderCandidate, SourceQuery, SourceQueryItem, SourceQueryLayout,
    SourceQueryLayoutItem, SourceQueryPage, SourceQuerySearchPage, SourceQuerySearchRequest,
    SourceQuerySelection, SourceQuerySelectionRequest,
};
pub use source_scope::SourceFolderIdentity;
pub use trash_history::{MAX_TERMINAL_TRASH_HISTORY, TrashHistoryEntry, TrashHistoryPage};
pub use trash_journal::{MAX_ACTIVE_TRASH_OPERATIONS, PreparedTrash, TrashOperation, TrashState};
pub use viewer_session::{
    ViewerSessionBoardCheckpoint, ViewerSessionCameraMode, ViewerSessionCheckpoint, ViewerSessionDestination,
    ViewerSessionRead, ViewerSessionReceipt, ViewerSessionRestore, ViewerSessionRestoredBoard,
    ViewerSessionRestoredDestination,
};

use std::path::PathBuf;

use atlas_geometry_core::{GeometryError, NormalizedRect};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdKeyError};
use atlas_native_path_key::{NativePathKey, NativePathKeyError, NativePathKind};
use atlas_reconciliation_core::{ReconciliationError, ReconciliationInputError};
use atlas_rename_core::{NativeTimestamp, RenameFingerprint, RenameJournalError};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use assets::MAX_ASSET_NOTE_CHARS;
use browse::MAX_BROWSE_LOCATION_KEYS;
use canvas::MAX_CANVAS_POSITION_BATCH;
use collections::MAX_COLLECTION_NAME_CHARS;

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl CanvasRect {
    const MAX_ABSOLUTE_COORDINATE: f64 = 1_000_000_000.0;
    const MAX_DIMENSION: f64 = 1_000_000.0;

    /// Builds a finite, positive world-space rectangle suitable for durable Canvas storage.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidCanvasRect`] when a coordinate is not finite, when a
    /// dimension is not positive, or when the rectangle exceeds the defensive world bounds.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, CatalogError> {
        let finite = [x, y, width, height].into_iter().all(f64::is_finite);
        if !finite
            || x.abs() > Self::MAX_ABSOLUTE_COORDINATE
            || y.abs() > Self::MAX_ABSOLUTE_COORDINATE
            || !(0.0..=Self::MAX_DIMENSION).contains(&width)
            || !(0.0..=Self::MAX_DIMENSION).contains(&height)
            || width == 0.0
            || height == 0.0
        {
            return Err(CatalogError::InvalidCanvasRect);
        }
        Ok(Self { x, y, width, height })
    }

    #[must_use]
    pub const fn to_array(self) -> [f64; 4] {
        [self.x, self.y, self.width, self.height]
    }
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("catalog I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("catalog SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("catalog uses newer schema version {found}; this application supports at most {supported}")]
    UnsupportedSchemaVersion { found: i64, supported: i64 },
    #[error(
        "catalog schema version {found} is not this build's version {expected}; the owning application must migrate it"
    )]
    ReadOnlyCatalogNotCurrent { found: i64, expected: i64 },
    #[error("rating must be between 0 and 5, received {0}")]
    InvalidRating(u8),
    #[error("minimum browse rating must be between 1 and 5, received {0}")]
    InvalidMinimumBrowseRating(u8),
    #[error("browse folder prefix is empty, too long, or contains path traversal")]
    InvalidBrowseFolderPrefix,
    #[error("asset notes must contain at most {MAX_ASSET_NOTE_CHARS} characters")]
    AssetNoteTooLong,
    #[error("collection names must contain between 1 and {MAX_COLLECTION_NAME_CHARS} visible characters")]
    InvalidCollectionName,
    #[error("manual collection {0} does not exist")]
    ManualCollectionNotFound(Uuid),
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
    #[error("asset location capability does not exist or is not owned by the requested asset")]
    AssetLocationNotFound,
    #[error("board document input or stored state is invalid")]
    InvalidBoardDocument,
    #[error("board document {0} is unavailable")]
    BoardDocumentNotFound(Uuid),
    #[error("board operation input or durable evidence is invalid")]
    InvalidBoardOperation,
    #[error("board operation exceeds its bounded command, history or hierarchy limit")]
    BoardOperationLimit,
    #[error("board document capacity of 100000 retained nodes exceeded (including hidden history records)")]
    BoardCapacityExceeded,
    #[error("no board history entry is available in that direction")]
    BoardHistoryUnavailable,
    #[error("board document revision has changed")]
    BoardRevisionConflict,
    #[error("viewer session input or stored metadata is invalid")]
    InvalidViewerSession,
    #[error("viewer session generation was superseded; its previous outcome is unknown")]
    ViewerSessionSuperseded,
    #[error("viewer session generation belongs to another checkpoint envelope")]
    ViewerSessionConflict,
    #[error("viewer session generation counter is exhausted")]
    ViewerSessionGenerationExhausted,
    #[error("trash operation evidence or phase is invalid")]
    InvalidTrashOperation,
    #[error("at most 1024 active trash operations may be retained")]
    TrashOperationLimit,
    #[error("at most {MAX_BROWSE_LOCATION_KEYS} browse locations may be requested at once")]
    BrowseLocationLimitExceeded,
    #[error("asset {0} appears more than once in a batch mutation")]
    DuplicateAssetMutation(Uuid),
    #[error("asset {0} does not have valid pixel dimensions")]
    MissingAssetDimensions(Uuid),
    #[error("catalogue contains a malformed geometry row for asset {0}")]
    MalformedGeometry(Uuid),
    #[error("Canvas rectangles must be finite, positive, and inside the supported world bounds")]
    InvalidCanvasRect,
    #[error("Canvas position batches must contain between 1 and {MAX_CANVAS_POSITION_BATCH} locations")]
    InvalidCanvasPositionBatch,
    #[error("asset location {0} appears more than once in a Canvas position batch")]
    DuplicateCanvasPosition(Uuid),
    #[error("catalogue native path key is invalid: {0}")]
    NativePath(#[from] NativePathKeyError),
    #[error("catalogue native file identity key is invalid: {0}")]
    NativeFileId(#[from] NativeFileIdKeyError),
    #[error("catalogue reconciliation input is invalid: {0}")]
    ReconciliationInput(#[from] ReconciliationInputError),
    #[error("catalogue root identity is ambiguous")]
    AmbiguousRootIdentity,
    #[error("catalogue contains a malformed recent library root")]
    MalformedRecentLibraryRoot,
    #[error("catalogue source {0} does not exist")]
    RootNotFound(Uuid),
    #[error("catalogue contains a malformed source scan preference")]
    MalformedScanPreference,
    #[error("chosen source names must contain between 1 and 80 visible characters")]
    InvalidChosenSourceName,
    #[error("at most 24 sources may be chosen")]
    ChosenSourceLimitExceeded,
    #[error("source {0} has not been explicitly chosen")]
    SourceNotChosen(Uuid),
    #[error("source query membership must contain between 1 and 24 distinct sources")]
    InvalidSourceQueryMembership,
    #[error("the selected folder no longer matches source {0}; select it again")]
    SourceScanIdentityChanged(Uuid),
    #[error("source query {0} does not exist")]
    SourceQueryNotFound(Uuid),
    #[error("source query {query_id} revision changed: expected {expected}, current {actual}")]
    SourceQueryRevisionConflict {
        query_id: Uuid,
        expected: u64,
        actual: u64,
    },
    #[error("source query pages must contain between 1 and 5000 items")]
    InvalidSourceQueryPage,
    #[error("source query search requires 1 to 100 results and at most 512 bytes of text")]
    InvalidSourceQuerySearch,
    #[error("source selection requires at most 50000 distinct display identities")]
    InvalidSourceQuerySelection,
    #[error("source query selections must contain between 1 and 5000 distinct display identities")]
    InvalidSourceQueryItems,
    #[error("display item {item_id} is not in source query {query_id} at the requested view")]
    SourceQueryItemNotFound { query_id: Uuid, item_id: Uuid },
    #[error("catalogue contains malformed source query data")]
    MalformedSourceQuery,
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
    #[error("scan {scan_id} contains a successful decode without one matching native path observation")]
    ScanAssetWithoutObservation { scan_id: Uuid },
    #[error("scan {scan_id} replays conflicting data for an observed native path")]
    ConflictingScanObservation { scan_id: Uuid },
    #[error("scan {scan_id} has staged observations that require V21F reconciliation before completion")]
    StagedReconciliationPending { scan_id: Uuid },
    #[error("scan {scan_id} batch starts after the durable scan cursor")]
    ScanBatchGap { scan_id: Uuid },
    #[error("scan {scan_id} batch regresses, overlaps, or changes immutable progress")]
    ScanBatchProgressConflict { scan_id: Uuid },
    #[error("scan {scan_id} completed with a different filesystem scope than its lease")]
    ScanScopeConflict { scan_id: Uuid },
    #[error("scan reconciliation is ambiguous or malformed: {0}")]
    Reconciliation(#[from] ReconciliationError),
    #[error("file type candidate page must contain between 1 and 128 entries")]
    InvalidFileTypeCandidateQuery,
    #[error("file type pending generation page must contain between 1 and 128 entries")]
    InvalidFileTypePendingGenerationQuery,
    #[error("file type scan generation {generation} is stale for root {root_id}")]
    FileTypeScanGenerationStale { root_id: Uuid, generation: Uuid },
    #[error("catalogue contains malformed file type detection evidence")]
    MalformedFileTypeDetection,
    #[error("rename journal input is invalid: {0}")]
    RenameJournal(#[from] RenameJournalError),
    #[error("rename journal contains malformed durable data")]
    MalformedRenameJournal,
    #[error("rename undo parent is unavailable or incompatible")]
    RenameUndoParentInvalid,
    #[error("rename undo already exists for this parent operation")]
    RenameUndoAlreadyExists,
    #[error("rename operation history query is invalid")]
    InvalidRenameOperationQuery,
    #[error("rename journal checkpoint lost optimistic ownership for operation {operation_id}")]
    RenameCheckpointConflict { operation_id: Uuid },
    #[error("rename source evidence changed for location {location_id}")]
    RenameSourceChanged { location_id: Uuid },
    #[error("rename target is not contained by the operation root for location {location_id}")]
    RenameTargetOutsideRoot { location_id: Uuid },
    #[error("rename target is already owned by another catalogue location")]
    RenameTargetCatalogConflict,
    #[error("rename journal failure code is invalid")]
    InvalidRenameFailureCode,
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
    viewer_session_cache: viewer_session::ValidationCache,
}

#[cfg(test)]
mod tests;
