#[cfg(test)]
#[path = "board-append-sql-probe.rs"]
mod board_append_sql_probe;
#[cfg(test)]
#[path = "board-source-append-bench.rs"]
mod board_source_append_bench;
#[cfg(test)]
#[path = "board-transform-phase-bench.rs"]
mod board_transform_phase_bench;
#[path = "catalog-lease.rs"]
mod catalog_lease;
#[cfg(test)]
#[path = "catalog-open-version-tests.rs"]
mod catalog_open_version_tests;
mod read_only_open;
pub use catalog_lease::{CatalogLease, CatalogLeaseError};
#[cfg(test)]
#[path = "legacy-board-bench.rs"]
mod legacy_board_bench;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[path = "board-append.rs"]
mod board_append;
#[path = "board-source-append.rs"]
mod board_source_append;
pub use board_source_append::{BoardSourceSelection, MAX_BOARD_SOURCE_SELECTION};
#[path = "board-documents.rs"]
mod board_documents;
#[path = "board-node-operations.rs"]
mod board_node_operations;
#[path = "board-operations.rs"]
mod board_operations;
pub use board_append::BoardAppendAsset;
#[path = "board-marquee.rs"]
mod board_marquee;
#[path = "board-scale.rs"]
mod board_scale;
#[path = "board-selection.rs"]
mod board_selection;
#[path = "viewer-session.rs"]
mod viewer_session;
pub use viewer_session::{
    ViewerSessionBoardCheckpoint, ViewerSessionCameraMode, ViewerSessionCheckpoint, ViewerSessionDestination,
    ViewerSessionRead, ViewerSessionReceipt, ViewerSessionRestore, ViewerSessionRestoredBoard,
    ViewerSessionRestoredDestination,
};
#[path = "board-translation.rs"]
mod board_translation;
pub use board_marquee::{BoardMarqueeMode, BoardMarqueeSelection};
pub use board_scale::BoardScale;
pub use board_selection::{
    BoardRestoredSelection, BoardSelectionSnapshot, BoardSelectionToken, MAX_BOARD_SELECTION_EXCEPTIONS,
};
#[path = "board-overview.rs"]
mod board_overview;
#[path = "board-spatial.rs"]
mod board_spatial;
#[path = "board-viewport.rs"]
mod board_viewport;
#[path = "board-visible-extent.rs"]
mod board_visible_extent;
pub use board_documents::{
    BoardAssetNode, BoardAssetNodesPage, BoardCamera, BoardDocument, BoardDocumentsPage, BoardNodeId,
};
pub use board_node_operations::{
    BoardNode, BoardNodeKind, BoardNodeMutation, BoardNodesPage, BoardTransform, MAX_BOARD_MUTATION_NODES,
};
pub use board_operations::{
    BoardCameraRevision, BoardCommand, BoardHistoryStatus, BoardOperationReceipt, MAX_BOARD_HISTORY_ENTRIES,
    MAX_BOARD_OPERATION_RECEIPTS,
};
pub use board_overview::{BoardOverview, BoardOverviewCell, MAX_BOARD_OVERVIEW_CELLS};
pub use board_spatial::{
    BoardSpatialBounds, BoardSpatialCursor, BoardSpatialExtent, BoardSpatialPage,
    MAX_BOARD_SPATIAL_CANDIDATES, MAX_BOARD_SPATIAL_NODES,
};
pub use board_viewport::{BoardViewportNode, BoardViewportPage, BoardViewportResource};
pub use board_visible_extent::{BoardFitTarget, MAX_BOARD_FIT_IDS};
mod location_availability;
mod rename_aliases;
mod rename_query_history;
mod rename_scope;
pub use rename_query_history::{SourceQueryRenameCursor, SourceQueryRenameOperationsPage};
mod source_query;
mod source_scope;
#[path = "trash-history.rs"]
mod trash_history;
#[path = "trash-journal.rs"]
mod trash_journal;
pub use source_query::{
    ChosenSource, ChosenSourceBatch, SourceFolderCandidate, SourceQuery, SourceQueryItem, SourceQueryLayout,
    SourceQueryLayoutItem, SourceQueryPage, SourceQuerySearchPage, SourceQuerySearchRequest,
    SourceQuerySelection, SourceQuerySelectionRequest,
};
pub use source_scope::SourceFolderIdentity;
pub use trash_history::{MAX_TERMINAL_TRASH_HISTORY, TrashHistoryEntry, TrashHistoryPage};
pub use trash_journal::{MAX_ACTIVE_TRASH_OPERATIONS, PreparedTrash, TrashOperation, TrashState};

use fs2::FileExt;

use atlas_file_type_core::{
    ConfidenceScore, DetectedFileType, DetectionDecision, DetectorDescriptor, ExtensionAssessment,
    FileTypeCandidate, FileTypeSourceFingerprint,
};
use atlas_geometry_core::{GeometryEdit, GeometryError, NormalizedRect, PixelSize};
use atlas_library_scanner::{ScanBatch, ScanCompletion, ScanReport, ScannedAsset};
use atlas_native_file_id::{
    NativeFileIdKey, NativeFileIdKeyError, NativeFileIdPlatform, NativeFileIdProbe, probe_path,
};
use atlas_native_path_key::{NativePathKey, NativePathKeyError, NativePathKind, NativePathPlatform};
use atlas_reconciliation_core::{
    AssetId as PlannerAssetId, AssetTarget, ExistingLocation as PlannerExistingLocation, FileIdDisposition,
    FileIdKey as PlannerFileIdKey, LocationId as PlannerLocationId, NewAssetToken,
    Observation as PlannerObservation, PathKey as PlannerPathKey, ReconciliationAction, ReconciliationError,
    ReconciliationInputError, ReconciliationPlan, plan_conservative_merge, plan_reconciliation,
};
use atlas_rename_core::{
    NativeTimestamp, PreparedRenameEntry, PreparedRenameOperation, RenameEntryState, RenameFingerprint,
    RenameJournalError, RenameOperationLineage, RenameOperationState, TransitionKind,
};
use rusqlite::{Connection, OptionalExtension, Transaction, functions::FunctionFlags, params};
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
const LOCATION_OWNER_INDEX_MIGRATION_VERSION: i64 = 9;
const CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION: i64 = 10;
const RENAME_JOURNAL_MIGRATION_VERSION: i64 = 11;
const RENAME_LINEAGE_MIGRATION_VERSION: i64 = 12;
const SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION: i64 = 13;
const FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION: i64 = 14;
const CANVAS_BOARDS_MIGRATION_VERSION: i64 = 15;
const SCAN_SCOPE_MIGRATION_VERSION: i64 = 16;
const SOURCE_QUERY_MIGRATION_VERSION: i64 = 17;
const SOURCE_SELECTION_MIGRATION_VERSION: i64 = 18;
const FILE_LOCATION_AVAILABILITY_MIGRATION_VERSION: i64 = 19;
const RENAME_SOURCE_OWNERSHIP_MIGRATION_VERSION: i64 = 20;
const TRASH_JOURNAL_MIGRATION_VERSION: i64 = 21;
const MOODBOARD_MIGRATION_VERSION: i64 = 22;
const BOARD_OPERATIONS_MIGRATION_VERSION: i64 = 23;
const BOARD_SPATIAL_MIGRATION_VERSION: i64 = 24;
const BOARD_GEOMETRY_HISTORY_MIGRATION_VERSION: i64 = 25;
const MAX_BROWSE_LOCATION_KEYS: usize = 10_000;
const MAX_COLLECTION_NAME_CHARS: usize = 80;
const MAX_USER_RENAME_OPERATION_PAGE_SIZE: usize = 100;
const MAX_ASSET_NOTE_CHARS: usize = 8_192;
const MAX_CANVAS_POSITION_BATCH: usize = 4_096;
const USER_NOTE_NAMESPACE: &str = "user";
const USER_NOTE_KEY: &str = "note";
const BOARD_SIZE_HISTORY_MIGRATION_VERSION: i64 = 26;
const BOARD_PRESENCE_HISTORY_MIGRATION_VERSION: i64 = 27;
const VIEWER_SESSION_MIGRATION_VERSION: i64 = 28;
const CURRENT_SCHEMA_VERSION: i64 = VIEWER_SESSION_MIGRATION_VERSION;
const MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE: usize = 128;
const MAX_FILE_TYPE_PENDING_GENERATION_PAGE_SIZE: usize = 128;
const FILE_TYPE_CANDIDATES_FROM_START_SQL: &str =
    "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
            locations.byte_size, locations.modified_at_seconds,
            locations.modified_at_nanoseconds,
            cache.root_id, cache.relative_path_key, cache.claimed_extension,
            cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
            cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
            cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
            cache.type_group, cache.score, cache.decision, cache.extension_assessment,
            cache.created_at_ms, cache.updated_at_ms
     FROM asset_locations AS locations
     LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
     WHERE locations.root_id = ?1
       AND locations.path_key_verified = 1
       AND locations.relative_path_key IS NOT NULL
       AND locations.file_id_key IS NOT NULL
       AND locations.modified_at_seconds IS NOT NULL
       AND locations.modified_at_nanoseconds IS NOT NULL
     ORDER BY locations.location_id
     LIMIT ?2";
const FILE_TYPE_CANDIDATES_AFTER_SQL: &str =
    "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
            locations.byte_size, locations.modified_at_seconds,
            locations.modified_at_nanoseconds,
            cache.root_id, cache.relative_path_key, cache.claimed_extension,
            cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
            cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
            cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
            cache.type_group, cache.score, cache.decision, cache.extension_assessment,
            cache.created_at_ms, cache.updated_at_ms
     FROM asset_locations AS locations
     LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
     WHERE locations.root_id = ?1
       AND locations.location_id > ?2
       AND locations.path_key_verified = 1
       AND locations.relative_path_key IS NOT NULL
       AND locations.file_id_key IS NOT NULL
       AND locations.modified_at_seconds IS NOT NULL
       AND locations.modified_at_nanoseconds IS NOT NULL
     ORDER BY locations.location_id
     LIMIT ?3";
const FILE_TYPE_PENDING_GENERATIONS_FROM_START_SQL: &str =
    "SELECT state.root_id, state.last_completed_scan_id
     FROM root_scan_state AS state
     JOIN roots ON roots.id = state.root_id
     WHERE state.last_completed_scan_id IS NOT NULL
       AND roots.path_key_verified = 1
       AND EXISTS (
         SELECT 1
         FROM asset_locations AS locations
         WHERE locations.root_id = state.root_id
           AND locations.path_key_verified = 1
           AND locations.relative_path_key IS NOT NULL
           AND locations.file_id_key IS NOT NULL
           AND locations.modified_at_seconds IS NOT NULL
           AND locations.modified_at_nanoseconds IS NOT NULL
           AND NOT EXISTS (
             SELECT 1
             FROM file_type_detections AS cache
             WHERE cache.location_id = locations.location_id
               AND cache.root_id = locations.root_id
               AND cache.relative_path_key = locations.relative_path_key
               AND cache.claimed_extension IS atlas_claimed_extension(locations.relative_path_key)
               AND cache.file_id_key = locations.file_id_key
               AND cache.byte_size = locations.byte_size
               AND cache.modified_at_seconds = locations.modified_at_seconds
               AND cache.modified_at_nanoseconds = locations.modified_at_nanoseconds
               AND cache.detector_id = ?1
               AND cache.adapter_version = ?2
               AND cache.model_version = ?3
               AND cache.detector_mode = ?4
           )
       )
     ORDER BY state.root_id
     LIMIT ?5";
const FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL: &str = "SELECT state.root_id, state.last_completed_scan_id
     FROM root_scan_state AS state
     JOIN roots ON roots.id = state.root_id
     WHERE state.root_id > ?1
       AND state.last_completed_scan_id IS NOT NULL
       AND roots.path_key_verified = 1
       AND EXISTS (
         SELECT 1
         FROM asset_locations AS locations
         WHERE locations.root_id = state.root_id
           AND locations.path_key_verified = 1
           AND locations.relative_path_key IS NOT NULL
           AND locations.file_id_key IS NOT NULL
           AND locations.modified_at_seconds IS NOT NULL
           AND locations.modified_at_nanoseconds IS NOT NULL
           AND NOT EXISTS (
             SELECT 1
             FROM file_type_detections AS cache
             WHERE cache.location_id = locations.location_id
               AND cache.root_id = locations.root_id
               AND cache.relative_path_key = locations.relative_path_key
               AND cache.claimed_extension IS atlas_claimed_extension(locations.relative_path_key)
               AND cache.file_id_key = locations.file_id_key
               AND cache.byte_size = locations.byte_size
               AND cache.modified_at_seconds = locations.modified_at_seconds
               AND cache.modified_at_nanoseconds = locations.modified_at_nanoseconds
               AND cache.detector_id = ?2
               AND cache.adapter_version = ?3
               AND cache.model_version = ?4
               AND cache.detector_mode = ?5
           )
       )
     ORDER BY state.root_id
     LIMIT ?6";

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
pub struct ManualCollectionSummary {
    pub id: Uuid,
    pub name: String,
    pub asset_count: usize,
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
    pub location_key: Uuid,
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
    pub canvas_rect: Option<CanvasRect>,
}

/// Complete-result metadata for native layout; deliberately excludes paths, previews and pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowseLayoutAsset {
    pub asset_id: Uuid,
    pub location_key: Uuid,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub quarter_turns: u8,
    pub crop_width: f64,
    pub crop_height: f64,
    pub canvas_rect: Option<CanvasRect>,
}

impl BrowseLayoutAsset {
    #[must_use]
    pub fn display_aspect(&self) -> f64 {
        let source = match (self.width, self.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => f64::from(width) / f64::from(height),
            _ => 4.0 / 3.0,
        };
        let oriented = if self.quarter_turns % 2 == 1 {
            1.0 / source
        } else {
            source
        };
        oriented * self.crop_width.clamp(0.000_1, 1.0) / self.crop_height.clamp(0.000_1, 1.0)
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

/// One exact, path-private location eligible for deferred file-type detection.
#[derive(Clone, Eq, PartialEq)]
pub struct FileTypeDetectionCandidate {
    root_id: Uuid,
    location_id: Uuid,
    absolute_path: NativePathKey,
    relative_path_key: NativePathKey,
    fingerprint: FileTypeSourceFingerprint,
    claimed_extension: Option<String>,
}

impl fmt::Debug for FileTypeDetectionCandidate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileTypeDetectionCandidate")
            .field("root_id", &self.root_id)
            .field("location_id", &self.location_id)
            .field("absolute_path", &"[redacted]")
            .field("relative_path_key", &"[redacted]")
            .field("fingerprint", &"[redacted]")
            .field("claimed_extension", &self.claimed_extension)
            .finish()
    }
}

impl FileTypeDetectionCandidate {
    #[must_use]
    /// Returns the owning catalogue root.
    pub const fn root_id(&self) -> Uuid {
        self.root_id
    }

    #[must_use]
    /// Returns the stable catalogue location identifier.
    pub const fn location_id(&self) -> Uuid {
        self.location_id
    }

    #[must_use]
    /// Returns the Rust-only absolute native path capability.
    pub const fn absolute_path(&self) -> &NativePathKey {
        &self.absolute_path
    }

    #[must_use]
    /// Returns the exact relative path fence.
    pub const fn relative_path_key(&self) -> &NativePathKey {
        &self.relative_path_key
    }

    #[must_use]
    /// Returns the exact file identity, size, and timestamp fence.
    pub const fn fingerprint(&self) -> &FileTypeSourceFingerprint {
        &self.fingerprint
    }

    #[must_use]
    /// Returns the conservative ASCII extension claim, without a leading dot.
    pub fn claimed_extension(&self) -> Option<&str> {
        self.claimed_extension.as_deref()
    }
}

/// One keyset page of cache misses eligible for deferred detection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileTypeDetectionCandidatePage {
    /// At most 128 path-private candidates.
    pub candidates: Vec<FileTypeDetectionCandidate>,
    /// Resume key after the last returned miss when another miss exists.
    pub next_after_location_id: Option<Uuid>,
}

/// One path-free authoritative scan generation that still has cache misses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileTypePendingGeneration {
    /// Owning catalogue root.
    pub root_id: Uuid,
    /// Current safe `last_completed_scan_id` for the root.
    pub generation: Uuid,
}

/// One stable keyset page of authoritative generations requiring deferred work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileTypePendingGenerationPage {
    /// At most 128 generations ordered by root identifier.
    pub generations: Vec<FileTypePendingGeneration>,
    /// Resume key after the last returned root when another generation exists.
    pub next_after_root_id: Option<Uuid>,
}

/// Path-free cached advisory detection that still matches current catalogue evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredFileTypeDetection {
    /// Owning catalogue root.
    pub root_id: Uuid,
    /// Stable catalogue location identifier.
    pub location_id: Uuid,
    /// Exact detector identity.
    pub descriptor: DetectorDescriptor,
    /// Bounded detector label.
    pub label: String,
    /// Bounded MIME type.
    pub mime_type: String,
    /// Bounded broad type group.
    pub group: String,
    /// Informative confidence in millionths.
    pub score: ConfidenceScore,
    /// Explicit adapter trust decision.
    pub decision: DetectionDecision,
    /// Advisory extension comparison.
    pub extension_assessment: ExtensionAssessment,
    /// Cache creation timestamp from `SQLite`.
    pub created_at_ms: i64,
    /// Last replacement timestamp from `SQLite`.
    pub updated_at_ms: i64,
}

/// Result of a source-fenced cache publication attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileTypeDetectionPublishStatus {
    /// The successful advisory result was inserted or replaced.
    Stored,
    /// Root generation, ownership, path, extension, fingerprint, or descriptor changed.
    Stale,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePage {
    pub root_id: Uuid,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<BrowseAssetRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseClassificationFilter {
    pub minimum_rating: Option<u8>,
    pub favorite_only: bool,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortField {
    #[default]
    Name,
    Modified,
    Captured,
    Size,
    Rating,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseSort {
    pub field: BrowseSortField,
    pub direction: BrowseSortDirection,
}

/// Decoder generation stored in preview cache paths. Entries from an older generation stay on disk
/// until ordinary maintenance evicts them, and every preview lookup refuses them.
pub const PREVIEW_DECODER_REVISION: u32 = 2;
pub const PREVIEW_DECODER_PATH_MARK: &str = "/decoder-2/";

const fn browse_order_sql(sort: BrowseSort) -> &'static str {
    match (sort.field, sort.direction) {
        (BrowseSortField::Name, BrowseSortDirection::Asc) => {
            "locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Name, BrowseSortDirection::Desc) => {
            "locations.relative_path COLLATE NOCASE DESC, assets.id DESC"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Asc) => {
            "locations.modified_at_seconds ASC, locations.modified_at_nanoseconds ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Modified, BrowseSortDirection::Desc) => {
            "locations.modified_at_seconds DESC, locations.modified_at_nanoseconds DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Asc) => {
            "assets.captured_at IS NULL ASC, assets.captured_at ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Captured, BrowseSortDirection::Desc) => {
            "assets.captured_at IS NULL ASC, assets.captured_at DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Size, BrowseSortDirection::Asc) => {
            "locations.byte_size ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Size, BrowseSortDirection::Desc) => {
            "locations.byte_size DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Asc) => {
            "assets.rating ASC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
        (BrowseSortField::Rating, BrowseSortDirection::Desc) => {
            "assets.rating DESC, locations.relative_path COLLATE NOCASE ASC, assets.id ASC"
        }
    }
}

const MAX_BROWSE_FOLDER_DEPTH: usize = 6;
const MAX_BROWSE_FOLDERS: usize = 256;
const MAX_BROWSE_FOLDER_PREFIX_CHARS: usize = 240;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseFolder {
    pub prefix: String,
    pub name: String,
    pub depth: u8,
    pub asset_count: usize,
}

fn normalize_browse_folder_prefix(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in value.replace('\\', "/").split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains("..") {
            return None;
        }
        parts.push(part.to_owned());
    }
    if parts.is_empty() || parts.len() > MAX_BROWSE_FOLDER_DEPTH {
        return None;
    }
    let prefix = parts.join("/");
    if prefix.chars().count() > MAX_BROWSE_FOLDER_PREFIX_CHARS {
        return None;
    }
    Some(prefix)
}

fn browse_folder_like_pattern(prefix: &str) -> String {
    format!(
        "{}/{}",
        prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_"),
        "%"
    )
}

fn browse_folder_like_param(prefix: Option<&str>) -> Result<Option<String>, CatalogError> {
    match prefix {
        None | Some("") => Ok(None),
        Some(value) => {
            let normalized =
                normalize_browse_folder_prefix(value).ok_or(CatalogError::InvalidBrowseFolderPrefix)?;
            Ok(Some(browse_folder_like_pattern(&normalized)))
        }
    }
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
    /// Images in the navigable scope. Distinct from [`Self::total`], which counts search hits.
    pub context_total: usize,
    pub assets: Vec<SearchBrowseAssetRecord>,
}

/// Optional navigation scope for one search. Absent fields keep the historical whole-root name order.
#[derive(Debug, Clone, Copy)]
pub struct SearchBrowseScope<'a> {
    pub collection_id: Option<Uuid>,
    pub filter: &'a BrowseClassificationFilter,
    pub sort: BrowseSort,
    pub folder_prefix: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseLocationsPage {
    pub root_id: Uuid,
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
    pub root_id: Uuid,
    pub recovered_scan_id: Option<Uuid>,
}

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
    root_id: Uuid,
    created_at_ms: i64,
    operation_id: Uuid,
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
        for (target, pair) in payload.iter_mut().zip(encoded.as_bytes().chunks_exact(2)) {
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

const USER_RENAME_OPERATION_BASE_QUERY: &str = "SELECT operation.operation_id, operation.root_id,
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
    pub source_location_key: Option<Uuid>,
    pub source_file_id_key: Option<NativeFileIdKey>,
    pub source_byte_size: Option<u64>,
    pub source_modified_at_ms: Option<i64>,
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

impl CatalogStore {
    /// Opens or creates a file-backed catalogue and applies its migrations.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the parent directory, `SQLite` connection, configuration, or a
    /// migration cannot be completed.
    pub fn open(config: &CatalogStoreConfig) -> Result<Self, CatalogError> {
        ensure_parent_directory(&config.database_path)?;
        let mut connection = Connection::open(&config.database_path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        if migrations_are_complete(&connection, config.enable_fts5)? {
            configure_connection(&connection, config.enable_wal)?;
        } else {
            let _open_guard = CATALOG_OPEN_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _open_file_guard = acquire_catalog_open_lock(&config.database_path)?;
            // Another opener may have migrated the file while this process waited for the lock.
            // Reject unknown formats before even changing the persistent journal mode.
            migrations_are_complete(&connection, config.enable_fts5)?;
            configure_connection(&connection, config.enable_wal)?;
            apply_migrations(&mut connection, config.enable_fts5)?;
        }

        Ok(Self {
            connection,
            fts5_enabled: config.enable_fts5,
            viewer_session_cache: viewer_session::ValidationCache::default(),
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
            viewer_session_cache: viewer_session::ValidationCache::default(),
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
    fn begin_scan_at_with_depth(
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
    fn apply_scan_batch_at(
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

    /// Creates one top-level manual collection with a stable opaque identifier.
    ///
    /// # Errors
    ///
    /// Returns an error when the normalized name is empty, contains control characters, exceeds
    /// the durable bound, or the transaction fails.
    pub fn create_manual_collection(
        &mut self,
        name: &str,
        created_at: i64,
    ) -> Result<ManualCollectionSummary, CatalogError> {
        let name = normalized_collection_name(name)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let sort_order = transaction.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1
             FROM collections
             WHERE parent_id IS NULL AND kind = 'manual'",
            [],
            |row| row.get::<_, i64>(0),
        )?;
        let id = Uuid::new_v4();
        transaction.execute(
            "INSERT INTO collections (
               id, parent_id, name, kind, query_json, sort_order, created_at, updated_at
             ) VALUES (?1, NULL, ?2, 'manual', NULL, ?3, ?4, ?4)",
            params![id, name, sort_order, created_at],
        )?;
        transaction.commit()?;
        Ok(ManualCollectionSummary {
            id,
            name,
            asset_count: 0,
        })
    }

    /// Lists top-level manual collections and their visible asset count for one catalogue root.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails or a count cannot be represented.
    pub fn list_manual_collections(
        &self,
        root_id: Uuid,
    ) -> Result<Vec<ManualCollectionSummary>, CatalogError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT
               collections.id,
               collections.name,
               (
                 SELECT COUNT(*)
                 FROM collection_items AS items
                 JOIN asset_locations AS locations ON locations.asset_id = items.asset_id
                 WHERE items.collection_id = collections.id
                   AND locations.root_id = ?1
                   AND locations.path_key_verified = 1
               ) AS asset_count
             FROM collections
             WHERE collections.parent_id IS NULL AND collections.kind = 'manual'
             ORDER BY collections.sort_order, collections.name COLLATE NOCASE, collections.id",
        )?;
        let rows = statement.query_map([root_id], |row| {
            Ok((
                row.get::<_, Uuid>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let (id, name, asset_count) = row?;
            collections.push(ManualCollectionSummary {
                id,
                name,
                asset_count: usize::try_from(asset_count).map_err(|_| CatalogError::IntegerOverflow {
                    field: "manual collection asset count",
                })?,
            });
        }
        Ok(collections)
    }

    /// Deletes one manual collection without deleting its assets or locations.
    ///
    /// # Errors
    ///
    /// Returns an error when the `SQLite` write fails.
    pub fn delete_manual_collection(&self, collection_id: Uuid) -> Result<bool, CatalogError> {
        Ok(self.connection.execute(
            "DELETE FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
        )? > 0)
    }

    /// Adds the assets owned by opaque, verified root locations to one manual collection.
    ///
    /// Every requested location must still belong to the requested root. Existing memberships are
    /// idempotent and do not count as changes.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized request, an unknown capability or collection, or a failed
    /// transaction.
    pub fn add_locations_to_manual_collection(
        &mut self,
        root_id: Uuid,
        collection_id: Uuid,
        location_keys: &[Uuid],
        added_at: i64,
    ) -> Result<usize, CatalogError> {
        let requested_count = self.prepare_collection_location_request(location_keys)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        require_manual_collection(&transaction, collection_id)?;
        verify_collection_location_request(&transaction, root_id, requested_count)?;
        let changed = transaction.execute(
            "WITH requested_assets AS (
               SELECT DISTINCT locations.asset_id
               FROM requested_collection_locations AS requested
               JOIN asset_locations AS locations ON locations.location_id = requested.location_id
               WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
             ),
             positioned AS (
               SELECT asset_id, ROW_NUMBER() OVER (ORDER BY asset_id) - 1 AS position_offset
               FROM requested_assets
             ),
             next_position AS (
               SELECT COALESCE(MAX(position), -1) + 1 AS value
               FROM collection_items
               WHERE collection_id = ?2
             )
             INSERT OR IGNORE INTO collection_items (collection_id, asset_id, position, added_at)
             SELECT ?2, positioned.asset_id, next_position.value + positioned.position_offset, ?3
             FROM positioned CROSS JOIN next_position",
            params![root_id, collection_id, added_at],
        )?;
        if changed > 0 {
            transaction.execute(
                "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
                params![collection_id, added_at],
            )?;
        }
        transaction.commit()?;
        Ok(changed)
    }

    /// Removes the assets owned by opaque, verified root locations from one manual collection.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized request, an unknown capability or collection, or a failed
    /// transaction.
    pub fn remove_locations_from_manual_collection(
        &mut self,
        root_id: Uuid,
        collection_id: Uuid,
        location_keys: &[Uuid],
        updated_at: i64,
    ) -> Result<usize, CatalogError> {
        let requested_count = self.prepare_collection_location_request(location_keys)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        require_manual_collection(&transaction, collection_id)?;
        verify_collection_location_request(&transaction, root_id, requested_count)?;
        let changed = transaction.execute(
            "DELETE FROM collection_items
             WHERE collection_id = ?1
               AND asset_id IN (
                 SELECT DISTINCT locations.asset_id
                 FROM requested_collection_locations AS requested
                 JOIN asset_locations AS locations ON locations.location_id = requested.location_id
                 WHERE locations.root_id = ?2 AND locations.path_key_verified = 1
               )",
            params![collection_id, root_id],
        )?;
        if changed > 0 {
            transaction.execute(
                "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
                params![collection_id, updated_at],
            )?;
        }
        transaction.commit()?;
        Ok(changed)
    }

    /// Loads one root-scoped page from a manual collection with optional classification filters.
    ///
    /// # Errors
    ///
    /// Returns an error when the collection is unavailable or browse validation fails.
    pub fn list_manual_collection_assets(
        &self,
        root_id: Uuid,
        collection_id: Uuid,
        filter: &BrowseClassificationFilter,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        require_manual_collection_on_connection(&self.connection, collection_id)?;
        self.list_sorted_manual_collection_assets(
            root_id,
            collection_id,
            filter,
            BrowseSort::default(),
            None,
            offset,
            limit,
        )
    }

    /// Loads one collection page using the caller-selected browse order as a tie-breaker.
    ///
    /// # Errors
    ///
    /// Returns an error when the collection is unavailable or browse validation fails.
    pub fn list_sorted_manual_collection_assets(
        &self,
        root_id: Uuid,
        collection_id: Uuid,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        require_manual_collection_on_connection(&self.connection, collection_id)?;
        self.list_scoped_browse_assets(
            root_id,
            Some(collection_id),
            filter,
            sort,
            folder_prefix,
            offset,
            limit,
        )
    }

    fn prepare_collection_location_request(&self, location_keys: &[Uuid]) -> Result<usize, CatalogError> {
        if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
            return Err(CatalogError::BrowseLocationLimitExceeded);
        }
        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS requested_collection_locations (
               location_id BLOB PRIMARY KEY CHECK(length(location_id) = 16)
             ) WITHOUT ROWID;
             DELETE FROM requested_collection_locations;",
        )?;
        let mut insert = self.connection.prepare_cached(
            "INSERT INTO requested_collection_locations(location_id) VALUES (?1)
             ON CONFLICT(location_id) DO NOTHING",
        )?;
        let mut unique = 0;
        for location_key in location_keys {
            unique += insert.execute([location_key])?;
        }
        Ok(unique)
    }

    /// Persists one freeform Canvas rectangle on the root's default board.
    ///
    /// The opaque location capability is checked against the requested root before any board is
    /// created. The default board and asset node are then upserted in one immediate transaction so
    /// another catalogue writer cannot expose a partial placement.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidCanvasRect`] for unsafe world coordinates,
    /// [`CatalogError::AssetLocationNotFound`] when the capability is stale or belongs to another
    /// root, or the underlying `SQLite` error.
    pub fn set_canvas_position(
        &mut self,
        root_id: Uuid,
        location_key: Uuid,
        rect: CanvasRect,
        updated_at_ms: i64,
    ) -> Result<CanvasRect, CatalogError> {
        let positions = self.set_canvas_positions(root_id, &[(location_key, rect)], updated_at_ms)?;
        Ok(positions[0].1)
    }

    /// Persists a bounded group of freeform Canvas rectangles atomically.
    ///
    /// Every opaque location capability must belong to the requested root. Validation, default-board
    /// creation and all node upserts share one immediate transaction, so a multi-image gesture is
    /// either fully visible or fully rolled back.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::InvalidCanvasPositionBatch`] for an empty or oversized group,
    /// [`CatalogError::DuplicateCanvasPosition`] for repeated locations, the same capability and
    /// rectangle errors as [`Self::set_canvas_position`], or the underlying `SQLite` error.
    pub fn set_canvas_positions(
        &mut self,
        root_id: Uuid,
        positions: &[(Uuid, CanvasRect)],
        updated_at_ms: i64,
    ) -> Result<Vec<(Uuid, CanvasRect)>, CatalogError> {
        if positions.is_empty() || positions.len() > MAX_CANVAS_POSITION_BATCH {
            return Err(CatalogError::InvalidCanvasPositionBatch);
        }
        let mut seen = HashSet::with_capacity(positions.len());
        let mut validated = Vec::with_capacity(positions.len());
        for &(location_key, rect) in positions {
            if !seen.insert(location_key) {
                return Err(CatalogError::DuplicateCanvasPosition(location_key));
            }
            validated.push((
                location_key,
                CanvasRect::new(rect.x, rect.y, rect.width, rect.height)?,
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut resolved = Vec::with_capacity(validated.len());
        {
            let mut resolve = transaction.prepare_cached(
                "SELECT asset_id
                 FROM asset_locations
                 WHERE root_id = ?1 AND location_id = ?2 AND path_key_verified = 1",
            )?;
            for &(location_key, rect) in &validated {
                let asset_id = resolve
                    .query_row(params![root_id, location_key], |row| row.get::<_, Uuid>(0))
                    .optional()?
                    .ok_or(CatalogError::AssetLocationNotFound)?;
                resolved.push((location_key, asset_id, rect));
            }
        }

        let proposed_board_id = Uuid::new_v4();
        transaction.execute(
            "INSERT INTO boards (
               id, name, camera_x, camera_y, camera_log2_zoom,
               created_at, updated_at, root_id, is_default
             ) VALUES (?1, 'Canvas', 0, 0, 0, ?2, ?2, ?3, 1)
             ON CONFLICT DO NOTHING",
            params![proposed_board_id, updated_at_ms, root_id],
        )?;
        let board_id = transaction.query_row(
            "SELECT id FROM boards WHERE root_id = ?1 AND is_default = 1",
            [root_id],
            |row| row.get::<_, Uuid>(0),
        )?;
        {
            let mut upsert = transaction.prepare_cached(
                "INSERT INTO board_nodes (
                   id, board_id, asset_id, parent_id, node_kind,
                   x, y, width, height, rotation_degrees, z_order,
                   locked, collapsed, payload_json, updated_at, location_id
                 ) VALUES (
                   ?1, ?2, ?3, NULL, 'asset',
                   ?4, ?5, ?6, ?7, 0,
                   COALESCE((SELECT MAX(z_order) + 1 FROM board_nodes WHERE board_id = ?2), 0),
                   0, 0, NULL, ?8, ?9
                 )
                 ON CONFLICT(id) DO UPDATE SET
                   asset_id = excluded.asset_id,
                   x = excluded.x,
                   y = excluded.y,
                   width = excluded.width,
                   height = excluded.height,
                   updated_at = excluded.updated_at",
            )?;
            let mut lookup = transaction.prepare_cached(
                "SELECT node_id FROM board_legacy_locations WHERE board_id = ?1 AND location_id = ?2",
            )?;
            let mut map = transaction.prepare_cached("INSERT INTO board_legacy_locations(board_id, location_id, node_id) VALUES (?1, ?2, ?3) ON CONFLICT(board_id, location_id) DO NOTHING")?;
            for &(location_key, asset_id, rect) in &resolved {
                let node_id = lookup
                    .query_row(params![board_id, location_key], |row| row.get::<_, Uuid>(0))
                    .optional()?
                    .unwrap_or_else(Uuid::new_v4);
                upsert.execute(params![
                    node_id,
                    board_id,
                    asset_id,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    updated_at_ms,
                    location_key,
                ])?;
                map.execute(params![board_id, location_key, node_id])?;
                record_board_node_source(&transaction, node_id, location_key)?;
            }
        }
        transaction.execute(
            "UPDATE boards SET updated_at = ?2 WHERE id = ?1",
            params![board_id, updated_at_ms],
        )?;
        transaction.commit()?;
        Ok(validated)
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
        self.list_filtered_browse_assets(root_id, &BrowseClassificationFilter::default(), offset, limit)
    }

    /// Loads one stable, classification-filtered page of browse assets for a root.
    ///
    /// Filters combine with `AND`. Rating means a minimum from one to five, favourite is an
    /// opt-in constraint, and a label matches exactly. Pagination is applied after filtering so
    /// consumers can assign dense layout indices from the returned offset.
    ///
    /// # Errors
    ///
    /// Returns an error when the minimum rating is outside one to five, paging values cannot be
    /// represented, `SQLite` access fails, or a stored browse row is malformed.
    pub fn list_filtered_browse_assets(
        &self,
        root_id: Uuid,
        filter: &BrowseClassificationFilter,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        self.list_sorted_browse_assets(root_id, filter, BrowseSort::default(), None, offset, limit)
    }

    /// Loads one classification-filtered page using the caller-selected browse order.
    ///
    /// # Errors
    ///
    /// Returns an error when the minimum rating is invalid or a stored browse row is malformed.
    pub fn list_sorted_browse_assets(
        &self,
        root_id: Uuid,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        self.list_scoped_browse_assets(root_id, None, filter, sort, folder_prefix, offset, limit)
    }

    /// Reads the complete ordered layout metadata in one `SQLite` statement. Uses the same scope and
    /// ordering as browse pages, without the correlated preview-cache lookup for each image.
    ///
    /// # Errors
    /// Returns an error for an invalid rating, malformed stored geometry or a `SQLite` failure.
    pub fn list_browse_layout(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
    ) -> Result<Vec<BrowseLayoutAsset>, CatalogError> {
        self.list_sorted_browse_layout(root_id, collection_id, filter, BrowseSort::default(), None)
    }

    /// Reads the complete ordered layout metadata using the caller-selected browse order.
    ///
    /// # Errors
    /// Returns an error for an invalid rating, malformed stored geometry or a `SQLite` failure.
    pub fn list_sorted_browse_layout(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
    ) -> Result<Vec<BrowseLayoutAsset>, CatalogError> {
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(folder_prefix)?;
        let layout_sql = format!(
            "SELECT assets.id, locations.location_id, assets.width, assets.height,
                    COALESCE(geometry.quarter_turns, 0),
                    COALESCE(geometry.crop_width, 1.0), COALESCE(geometry.crop_height, 1.0),
                    node.x, node.y, node.width, node.height
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards board ON board.root_id = locations.root_id AND board.is_default = 1
             LEFT JOIN board_legacy_locations legacy ON legacy.board_id = board.id
               AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes node ON node.id = legacy.node_id AND node.node_kind = 'asset'
             WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             ORDER BY
               CASE WHEN ?5 IS NULL THEN 0 ELSE (
                 SELECT items.position FROM collection_items items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ) END,
               {}",
            browse_order_sql(sort)
        );
        let mut statement = self.connection.prepare_cached(&layout_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| {
                let canvas_rect = row
                    .get::<_, Option<f64>>(7)?
                    .map(|x| {
                        Ok::<_, rusqlite::Error>(CanvasRect {
                            x,
                            y: row.get(8)?,
                            width: row.get(9)?,
                            height: row.get(10)?,
                        })
                    })
                    .transpose()?;
                Ok(BrowseLayoutAsset {
                    asset_id: row.get(0)?,
                    location_key: row.get(1)?,
                    width: row.get(2)?,
                    height: row.get(3)?,
                    quarter_turns: row.get(4)?,
                    crop_width: row.get(5)?,
                    crop_height: row.get(6)?,
                    canvas_rect,
                })
            },
        )?;
        let mut assets = Vec::new();
        for row in rows {
            let asset = row?;
            if let Some(rect) = asset.canvas_rect {
                CanvasRect::new(rect.x, rect.y, rect.width, rect.height)?;
            }
            assets.push(asset);
        }
        Ok(assets)
    }

    /// Lists distinct parent folders for the current root or collection, with recursive asset counts.
    ///
    /// # Errors
    ///
    /// Returns a `SQLite` error when the catalogue cannot be read.
    pub fn list_browse_folders(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
    ) -> Result<Vec<BrowseFolder>, CatalogError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT locations.relative_path
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items items
                 WHERE items.collection_id = ?2 AND items.asset_id = assets.id
               ))",
        )?;
        let rows = statement.query_map(params![root_id, collection_id], |row| row.get::<_, String>(0))?;
        let mut counts = BTreeMap::<String, usize>::new();
        for row in rows {
            let relative_path = row?;
            let normalized = relative_path.replace('\\', "/");
            let mut parts = normalized
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect::<Vec<_>>();
            if parts.len() <= 1 {
                continue;
            }
            parts.pop();
            let depth_limit = parts.len().min(MAX_BROWSE_FOLDER_DEPTH);
            for end in 1..=depth_limit {
                let prefix = parts[..end].join("/");
                *counts.entry(prefix).or_insert(0) += 1;
            }
        }
        Ok(counts
            .into_iter()
            .take(MAX_BROWSE_FOLDERS)
            .map(|(prefix, asset_count)| {
                let name = prefix
                    .rsplit_once('/')
                    .map_or(prefix.as_str(), |(_, leaf)| leaf)
                    .to_owned();
                let depth = u8::try_from(prefix.split('/').count().saturating_sub(1)).unwrap_or(0);
                BrowseFolder {
                    prefix,
                    name,
                    depth,
                    asset_count,
                }
            })
            .collect())
    }

    fn list_scoped_browse_assets(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        sort: BrowseSort,
        folder_prefix: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<BrowsePage, CatalogError> {
        if let Some(rating) = filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(folder_prefix)?;
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "browse total",
        })?;
        let query_limit = sqlite_usize(limit.max(1), "browse limit")?;
        let query_offset = sqlite_usize(offset, "browse offset")?;
        let browse_sql = format!(
            "SELECT
               assets.id,
               locations.root_id,
               COALESCE(roots.path_display, roots.path),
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
                   AND cache.source_location_id = locations.location_id
                   AND cache.source_file_id_key IS locations.file_id_key
                   AND cache.source_byte_size = locations.byte_size
                   AND cache.source_modified_at = locations.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path,
               locations.location_id,
               canvas_node.x,
               canvas_node.y,
               canvas_node.width,
               canvas_node.height
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards canvas_board
               ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
             LEFT JOIN board_legacy_locations legacy
               ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes canvas_node
               ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             ORDER BY
               CASE WHEN ?5 IS NULL THEN 0 ELSE (
                 SELECT items.position FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ) END,
               {}
             LIMIT ?7 OFFSET ?8",
            browse_order_sql(sort)
        );
        let mut statement = self.connection.prepare_cached(&browse_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
                query_limit,
                query_offset
            ],
            |row| stored_browse_asset_from_row(row, 0),
        )?;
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

    /// Loads the current browse rows and absolute layout positions for opaque location capabilities.
    ///
    /// The query remains root-scoped and bounded to the maximum rename batch size. It ranks the
    /// root once, then joins the requested capabilities through a temporary table so `SQLite` never
    /// receives one query per location.
    ///
    /// # Errors
    ///
    /// Returns an error when more than 10,000 capabilities are requested, `SQLite` access fails, or
    /// a stored browse row is malformed.
    pub fn list_browse_locations(
        &self,
        root_id: Uuid,
        location_keys: &[Uuid],
    ) -> Result<BrowseLocationsPage, CatalogError> {
        if location_keys.len() > MAX_BROWSE_LOCATION_KEYS {
            return Err(CatalogError::BrowseLocationLimitExceeded);
        }

        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS requested_browse_locations (
               location_id BLOB PRIMARY KEY CHECK(length(location_id) = 16)
             ) WITHOUT ROWID;
             DELETE FROM requested_browse_locations;",
        )?;
        {
            let mut insert = self.connection.prepare_cached(
                "INSERT INTO requested_browse_locations(location_id) VALUES (?1)
                 ON CONFLICT(location_id) DO NOTHING",
            )?;
            for location_key in location_keys {
                insert.execute([location_key])?;
            }
        }

        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM asset_locations WHERE root_id = ?1 AND path_key_verified = 1",
            [root_id],
            |row| row.get::<_, i64>(0),
        )?;
        let total = usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "browse total",
        })?;
        let mut statement = self.connection.prepare_cached(
            "WITH ranked AS (
               SELECT
                 assets.id AS asset_id,
                 locations.root_id AS root_id,
                 COALESCE(roots.path_display, roots.path) AS root_path,
                 locations.relative_path AS relative_path,
                 assets.media_type AS media_type,
                 assets.width AS width,
                 assets.height AS height,
                 assets.rating AS rating,
                 assets.favorite AS favorite,
                 assets.label AS label,
                 (assets.missing OR locations.file_action_missing) AS missing,
                 assets.geometry_revision AS geometry_revision,
                 COALESCE(geometry.quarter_turns, 0) AS quarter_turns,
                 COALESCE(geometry.straighten_degrees, 0) AS straighten_degrees,
                 geometry.crop_x AS crop_x,
                 geometry.crop_y AS crop_y,
                 geometry.crop_width AS crop_width,
                 geometry.crop_height AS crop_height,
                 (
                   SELECT cache.relative_path
                   FROM cache_entries cache
                   WHERE cache.asset_id = assets.id
                     AND cache.representation = 'preview'
                     AND cache.geometry_revision = assets.geometry_revision
                     AND cache.source_location_id = locations.location_id
                     AND cache.source_file_id_key IS locations.file_id_key
                     AND cache.source_byte_size = locations.byte_size
                     AND cache.source_modified_at = locations.modified_at
                     AND instr(cache.relative_path, '/decoder-2/') > 0
                   ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                   LIMIT 1
                 ) AS preview_cache_path,
                 locations.location_id AS location_id,
                 canvas_node.x AS canvas_x,
                 canvas_node.y AS canvas_y,
                 canvas_node.width AS canvas_width,
                 canvas_node.height AS canvas_height,
                 ROW_NUMBER() OVER (
                   ORDER BY locations.relative_path COLLATE NOCASE, assets.id
                 ) - 1 AS layout_index
               FROM asset_locations locations
               JOIN assets ON assets.id = locations.asset_id
               JOIN roots ON roots.id = locations.root_id
               LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
               LEFT JOIN boards canvas_board
                 ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
               LEFT JOIN board_legacy_locations legacy
                 ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
               LEFT JOIN board_nodes canvas_node
                 ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
               WHERE locations.root_id = ?1 AND locations.path_key_verified = 1
             )
             SELECT ranked.*
             FROM ranked
             JOIN requested_browse_locations requested
               ON requested.location_id = ranked.location_id
             ORDER BY ranked.layout_index",
        )?;
        let rows = statement.query_map([root_id], |row| {
            let stored = stored_browse_asset_from_row(row, 0)?;
            let layout_index = row.get::<_, i64>(24)?;
            Ok((stored, layout_index))
        })?;
        let mut assets = Vec::new();
        for row in rows {
            let (stored, layout_index) = row?;
            assets.push(SearchBrowseAssetRecord {
                layout_index: usize::try_from(layout_index).map_err(|_| CatalogError::IntegerOverflow {
                    field: "browse layout index",
                })?,
                asset: stored.try_into_browse_asset()?,
            });
        }
        Ok(BrowseLocationsPage {
            root_id,
            total,
            assets,
        })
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

    /// Lists authoritative root generations that still have misses for one detector descriptor.
    ///
    /// Results are path-free and ordered by `root_id`. Pagination uses two explicit range-seek
    /// statements and a read transaction snapshot; callers must start a new sweep from `None` to
    /// discover a newer generation committed for a root already passed by the current cursor.
    ///
    /// # Errors
    ///
    /// Returns a query error outside `1..=128`, a fail-closed decode error for malformed root or
    /// generation identifiers, or a catalogue error when the snapshot cannot be read.
    pub fn list_file_type_pending_generations(
        &self,
        descriptor: &DetectorDescriptor,
        after_root_id: Option<Uuid>,
        limit: usize,
    ) -> Result<FileTypePendingGenerationPage, CatalogError> {
        if limit == 0 || limit > MAX_FILE_TYPE_PENDING_GENERATION_PAGE_SIZE {
            return Err(CatalogError::InvalidFileTypePendingGenerationQuery);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let query_limit = sqlite_usize(limit.saturating_add(1), "file type pending generation page")?;
        let mut statement = transaction.prepare_cached(if after_root_id.is_some() {
            FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL
        } else {
            FILE_TYPE_PENDING_GENERATIONS_FROM_START_SQL
        })?;
        let mut rows = if let Some(after_root_id) = after_root_id {
            statement.query(params![
                after_root_id,
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                query_limit,
            ])?
        } else {
            statement.query(params![
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                query_limit,
            ])?
        };
        let mut generations = Vec::with_capacity(limit.saturating_add(1));
        while let Some(row) = rows.next()? {
            let root_id = row.get::<_, Uuid>(0)?;
            let generation = row.get::<_, Uuid>(1)?;
            if root_id.is_nil() || generation.is_nil() {
                return Err(CatalogError::MalformedFileTypeDetection);
            }
            generations.push(FileTypePendingGeneration { root_id, generation });
        }
        drop(rows);
        drop(statement);
        let next_after_root_id = if generations.len() > limit {
            generations.truncate(limit);
            generations.last().map(|entry| entry.root_id)
        } else {
            None
        };
        transaction.commit()?;
        Ok(FileTypePendingGenerationPage {
            generations,
            next_after_root_id,
        })
    }

    /// Lists source-fenced cache misses for one authoritative completed scan generation.
    ///
    /// The query uses `(location_id > after)` keyset pagination and never exposes native paths in
    /// serialization or debug output. A read transaction captures the root key once for the page.
    /// Existing cache rows remain valid across later scans when every path and fingerprint fence
    /// still matches; the generation only authorizes this scheduling snapshot.
    ///
    /// # Errors
    ///
    /// Returns an explicit stale-generation error when `generation` is not the root's latest safe
    /// staged completion, a query error outside `1..=128`, or a fail-closed native/cache decode
    /// error for malformed durable evidence.
    pub fn list_file_type_candidates(
        &self,
        root_id: Uuid,
        descriptor: &DetectorDescriptor,
        generation: Uuid,
        after_location_id: Option<Uuid>,
        limit: usize,
    ) -> Result<FileTypeDetectionCandidatePage, CatalogError> {
        if limit == 0 || limit > MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE {
            return Err(CatalogError::InvalidFileTypeCandidateQuery);
        }
        let transaction = self.connection.unchecked_transaction()?;
        let root_key = load_file_type_generation_root(&transaction, root_id, generation)?;
        let root_path = root_key.to_path_buf()?;
        let chunk_limit = sqlite_usize(MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE + 1, "file type candidate chunk")?;
        let mut cursor = after_location_id;
        let mut candidates = Vec::with_capacity(limit.saturating_add(1));
        let mut exhausted = false;
        while candidates.len() <= limit && !exhausted {
            let mut statement = transaction.prepare_cached(if cursor.is_some() {
                FILE_TYPE_CANDIDATES_AFTER_SQL
            } else {
                FILE_TYPE_CANDIDATES_FROM_START_SQL
            })?;
            let mut rows = if let Some(after_location_id) = cursor {
                statement.query(params![root_id, after_location_id, chunk_limit])?
            } else {
                statement.query(params![root_id, chunk_limit])?
            };
            let mut scanned = 0_usize;
            let mut last_scanned = None;
            while let Some(row) = rows.next()? {
                scanned = scanned.saturating_add(1);
                let candidate = decode_file_type_candidate_row(row, root_id, &root_path)?;
                last_scanned = Some(candidate.location_id());
                if decode_file_type_cache_row(row, 6, &candidate, descriptor)?.is_none() {
                    candidates.push(candidate);
                    if candidates.len() > limit {
                        break;
                    }
                }
            }
            if candidates.len() > limit {
                break;
            }
            exhausted = scanned < MAX_FILE_TYPE_CANDIDATE_PAGE_SIZE + 1;
            if let Some(last_scanned) = last_scanned {
                cursor = Some(last_scanned);
            } else {
                exhausted = true;
            }
        }
        let next_after_location_id = if candidates.len() > limit {
            candidates.truncate(limit);
            candidates.last().map(FileTypeDetectionCandidate::location_id)
        } else {
            None
        };
        transaction.commit()?;
        Ok(FileTypeDetectionCandidatePage {
            candidates,
            next_after_location_id,
        })
    }

    /// Reports whether a scan generation remains the root's latest safe completion.
    ///
    /// # Errors
    ///
    /// Returns a redacted catalogue error if the generation fence cannot be read.
    pub fn file_type_generation_is_current(
        &self,
        root_id: Uuid,
        generation: Uuid,
    ) -> Result<bool, CatalogError> {
        self.connection
            .query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM root_scan_state
                   WHERE root_id = ?1 AND last_completed_scan_id = ?2
                 )",
                params![root_id, generation],
                |row| row.get::<_, bool>(0),
            )
            .map_err(CatalogError::from)
    }

    /// Publishes one successful advisory result if the scan and every source fence remain current.
    ///
    /// No failure outcome is accepted by this API. The scan UUID authorizes publication but is not
    /// stored as cache validity: later scans may reuse the row when exact evidence is unchanged.
    ///
    /// # Errors
    ///
    /// Returns a catalogue error for malformed caller output, native evidence, integer overflow,
    /// or a failed transaction. Ordinary concurrent changes return `Stale` without writing.
    #[allow(
        clippy::too_many_arguments,
        reason = "every provenance fence is explicit at the cache publication boundary"
    )]
    pub fn publish_file_type_detection(
        &mut self,
        root_id: Uuid,
        generation: Uuid,
        expected_relative_path_key: &NativePathKey,
        expected_claimed_extension: Option<&str>,
        expected_fingerprint: &FileTypeSourceFingerprint,
        expected_descriptor: &DetectorDescriptor,
        result: &DetectedFileType,
    ) -> Result<FileTypeDetectionPublishStatus, CatalogError> {
        validate_file_type_result(result)?;
        let location_id = result.source_id();
        if result.descriptor != *expected_descriptor
            || result.source_fingerprint() != expected_fingerprint
            || expected_relative_path_key.kind() != NativePathKind::Relative
            || claimed_extension_for_relative_path(expected_relative_path_key)?
                != expected_claimed_extension.map(ToOwned::to_owned)
            || (expected_claimed_extension.is_none()
                && result.extension_assessment != ExtensionAssessment::Inconclusive)
        {
            return Ok(FileTypeDetectionPublishStatus::Stale);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = load_publishable_file_type_location(&transaction, root_id, generation, location_id)?;
        let Some((current_path, current_fingerprint)) = current else {
            transaction.commit()?;
            return Ok(FileTypeDetectionPublishStatus::Stale);
        };
        let current_claimed_extension = claimed_extension_for_relative_path(&current_path)?;
        if current_path != *expected_relative_path_key
            || current_claimed_extension.as_deref() != expected_claimed_extension
            || current_fingerprint != *expected_fingerprint
        {
            transaction.commit()?;
            return Ok(FileTypeDetectionPublishStatus::Stale);
        }
        let now_ms =
            transaction.query_row("SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)", [], |row| {
                row.get::<_, i64>(0)
            })?;
        transaction.execute(
            "INSERT INTO file_type_detections (
               location_id, root_id, relative_path_key, claimed_extension, file_id_key,
               byte_size, modified_at_seconds, modified_at_nanoseconds,
               detector_id, adapter_version, model_version, detector_mode,
               label, mime_type, type_group, score, decision, extension_assessment,
               created_at_ms, updated_at_ms
             ) VALUES (
               ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
               ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?19
             )
             ON CONFLICT(location_id) DO UPDATE SET
               root_id = excluded.root_id,
               relative_path_key = excluded.relative_path_key,
               claimed_extension = excluded.claimed_extension,
               file_id_key = excluded.file_id_key,
               byte_size = excluded.byte_size,
               modified_at_seconds = excluded.modified_at_seconds,
               modified_at_nanoseconds = excluded.modified_at_nanoseconds,
               detector_id = excluded.detector_id,
               adapter_version = excluded.adapter_version,
               model_version = excluded.model_version,
               detector_mode = excluded.detector_mode,
               label = excluded.label,
               mime_type = excluded.mime_type,
               type_group = excluded.type_group,
               score = excluded.score,
               decision = excluded.decision,
               extension_assessment = excluded.extension_assessment,
               updated_at_ms = excluded.updated_at_ms",
            params![
                location_id,
                root_id,
                current_path.as_blob(),
                current_claimed_extension,
                current_fingerprint.file_id().as_blob(),
                sqlite_integer(current_fingerprint.byte_size(), "file type source byte size")?,
                current_fingerprint.modified_seconds(),
                i64::from(current_fingerprint.modified_nanoseconds()),
                expected_descriptor.detector_id(),
                expected_descriptor.adapter_version(),
                expected_descriptor.model_version(),
                expected_descriptor.mode(),
                result.label.as_str(),
                result.mime_type.as_str(),
                result.group.as_str(),
                i64::from(result.score.parts()),
                detection_decision_storage_code(result.decision),
                extension_assessment_storage_code(result.extension_assessment),
                now_ms,
            ],
        )?;
        transaction.commit()?;
        Ok(FileTypeDetectionPublishStatus::Stored)
    }

    /// Loads a cached advisory result only when every current path, extension, source, and model
    /// fence still matches. Scan generation is intentionally not a cache-validity condition.
    ///
    /// # Errors
    ///
    /// Returns a fail-closed native/cache decode error for malformed durable evidence.
    pub fn get_current_file_type_detection(
        &self,
        root_id: Uuid,
        location_id: Uuid,
        descriptor: &DetectorDescriptor,
    ) -> Result<Option<StoredFileTypeDetection>, CatalogError> {
        let root_path = self
            .connection
            .query_row(
                "SELECT path_key FROM roots WHERE id = ?1 AND path_key_verified = 1",
                [root_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(NativePathKey::from_blob)
            .transpose()?
            .filter(|key| key.kind() == NativePathKind::Absolute)
            .ok_or(CatalogError::AssetLocationNotFound)?
            .to_path_buf()?;
        let mut statement = self.connection.prepare_cached(
            "SELECT locations.location_id, locations.relative_path_key, locations.file_id_key,
                    locations.byte_size, locations.modified_at_seconds,
                    locations.modified_at_nanoseconds,
                    cache.root_id, cache.relative_path_key, cache.claimed_extension,
                    cache.file_id_key, cache.byte_size, cache.modified_at_seconds,
                    cache.modified_at_nanoseconds, cache.detector_id, cache.adapter_version,
                    cache.model_version, cache.detector_mode, cache.label, cache.mime_type,
                    cache.type_group, cache.score, cache.decision, cache.extension_assessment,
                    cache.created_at_ms, cache.updated_at_ms
             FROM asset_locations AS locations
             LEFT JOIN file_type_detections AS cache ON cache.location_id = locations.location_id
             WHERE locations.root_id = ?1 AND locations.location_id = ?2
               AND locations.path_key_verified = 1
               AND locations.relative_path_key IS NOT NULL
               AND locations.file_id_key IS NOT NULL
               AND locations.modified_at_seconds IS NOT NULL
               AND locations.modified_at_nanoseconds IS NOT NULL",
        )?;
        let mut rows = statement.query(params![root_id, location_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let candidate = decode_file_type_candidate_row(row, root_id, &root_path)?;
        decode_file_type_cache_row(row, 6, &candidate, descriptor)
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
               relative_path, byte_size, source_location_id, source_file_id_key,
               source_byte_size, source_modified_at, last_accessed_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(cache_key) DO UPDATE SET
               relative_path = excluded.relative_path,
               byte_size = excluded.byte_size,
               source_location_id = excluded.source_location_id,
               source_file_id_key = excluded.source_file_id_key,
               source_byte_size = excluded.source_byte_size,
               source_modified_at = excluded.source_modified_at,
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
                entry.source_location_key,
                entry.source_file_id_key.as_ref().map(NativeFileIdKey::as_blob),
                entry
                    .source_byte_size
                    .map(|value| sqlite_integer(value, "cache source byte size"))
                    .transpose()?,
                entry.source_modified_at_ms,
                entry.last_accessed_at,
                entry.created_at,
            ],
        )?;
        Ok(())
    }

    /// Counts persisted cache-entry rows.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn cache_entry_count(&self) -> Result<i64, CatalogError> {
        self.connection
            .query_row("SELECT COUNT(*) FROM cache_entries", [], |row| row.get(0))
            .map_err(CatalogError::from)
    }

    /// Finds the most recently accessed path for an exact cache representation.
    ///
    /// # Errors
    ///
    /// Returns an error when the geometry revision exceeds `SQLite`'s range or the query fails.
    pub fn cache_entry_path(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        representation: &str,
        lod: u32,
        geometry_revision: u64,
    ) -> Result<Option<PathBuf>, CatalogError> {
        let geometry_revision = sqlite_integer(geometry_revision, "cache geometry revision")?;
        self.connection
            .query_row(
                "SELECT cache.relative_path
                 FROM cache_entries cache
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND location.location_id = ?2
                   AND location.asset_id = cache.asset_id
                   AND cache.representation = ?3
                   AND cache.lod = ?4
                   AND cache.geometry_revision = ?5
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY cache.last_accessed_at DESC
                 LIMIT 1",
                params![
                    asset_id,
                    location_key,
                    representation,
                    i64::from(lod),
                    geometry_revision,
                ],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map(|path| path.map(PathBuf::from))
            .map_err(CatalogError::from)
    }

    /// Highest current preview at or below `max_lod`, preferring 640 over 160.
    ///
    /// # Errors
    ///
    /// Returns an error when `SQLite` access fails.
    pub fn current_preview_relative_path(
        &self,
        asset_id: Uuid,
        location_key: Uuid,
        max_lod: u32,
    ) -> Result<Option<PathBuf>, CatalogError> {
        self.connection
            .query_row(
                "SELECT cache.relative_path
                 FROM cache_entries cache
                 JOIN assets ON assets.id = cache.asset_id
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND location.location_id = ?2
                   AND location.asset_id = cache.asset_id
                   AND cache.representation = 'preview'
                   AND cache.lod > 0
                   AND cache.lod <= ?3
                   AND cache.geometry_revision = assets.geometry_revision
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY cache.lod DESC, cache.last_accessed_at DESC
                 LIMIT 1",
                params![asset_id, location_key, i64::from(max_lod)],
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
                    relative_path, byte_size, last_accessed_at, created_at,
                    source_location_id, source_file_id_key, source_byte_size, source_modified_at
             FROM cache_entries
             WHERE representation = ?1
             ORDER BY last_accessed_at ASC, created_at ASC, cache_key ASC",
        )?;
        let rows = statement.query_map([representation], |row| {
            let geometry_revision = row.get::<_, i64>(4)?;
            let byte_size = row.get::<_, i64>(7)?;
            let source_byte_size = row.get::<_, Option<i64>>(12)?;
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
                source_location_key: row.get(10)?,
                source_file_id_key: row
                    .get::<_, Option<Vec<u8>>>(11)?
                    .as_deref()
                    .map(NativeFileIdKey::try_from_blob)
                    .transpose()
                    .map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            11,
                            rusqlite::types::Type::Blob,
                            Box::new(error),
                        )
                    })?,
                source_byte_size: source_byte_size
                    .map(|value| {
                        u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(12, value))
                    })
                    .transpose()?,
                source_modified_at_ms: row.get(13)?,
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
        location_key: Uuid,
        representation: &str,
        relative_path: &Path,
    ) -> Result<bool, CatalogError> {
        let found = self
            .connection
            .query_row(
                "SELECT 1
                 FROM cache_entries cache
                 JOIN assets ON assets.id = cache.asset_id
                 JOIN asset_locations location ON location.location_id = cache.source_location_id
                 WHERE cache.asset_id = ?1
                   AND cache.representation = ?2
                   AND cache.relative_path = ?3
                   AND cache.geometry_revision = assets.geometry_revision
                   AND location.location_id = ?4
                   AND location.asset_id = cache.asset_id
                   AND cache.source_file_id_key IS location.file_id_key
                   AND cache.source_byte_size = location.byte_size
                   AND cache.source_modified_at = location.modified_at
                 LIMIT 1",
                params![
                    asset_id,
                    representation,
                    path_to_database_text(relative_path),
                    location_key,
                ],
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
        bump_source_search_revision(&transaction, document.asset_id)?;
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

    /// Searches one root with the historical whole-library name order.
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
        let filter = BrowseClassificationFilter::default();
        self.search_scoped_browse_assets(
            root_id,
            query,
            offset,
            limit,
            SearchBrowseScope {
                collection_id: None,
                filter: &filter,
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )
    }

    /// Searches inside the same set and order used by grid and Photo navigation.
    ///
    /// Hits stay ranked by relevance. `layout_index` is the row number `SQLite` assigns over that
    /// navigable set, so Rust does not walk the catalogue to reconstruct positions. `total` counts
    /// hits. `context_total` counts the navigable set.
    ///
    /// # Errors
    ///
    /// Returns an error when `FTS5` is disabled, the scope is invalid, paging values cannot be
    /// represented, `SQLite` access fails, or a stored browse row is malformed.
    #[allow(
        clippy::too_many_lines,
        reason = "the navigable search statement stays beside its nine bound parameters"
    )]
    pub fn search_scoped_browse_assets(
        &self,
        root_id: Uuid,
        query: &str,
        offset: usize,
        limit: usize,
        scope: SearchBrowseScope<'_>,
    ) -> Result<SearchBrowsePage, CatalogError> {
        if !self.fts5_enabled {
            return Err(CatalogError::Fts5Disabled);
        }
        if let Some(rating) = scope.filter.minimum_rating
            && !(1..=5).contains(&rating)
        {
            return Err(CatalogError::InvalidMinimumBrowseRating(rating));
        }
        let folder_like = browse_folder_like_param(scope.folder_prefix)?;
        let context_total =
            self.scoped_browse_count(root_id, scope.collection_id, scope.filter, folder_like.as_deref())?;
        let normalized_query = query.trim().to_owned();
        let Some(fts_query) = fts_prefix_query(&normalized_query) else {
            return Ok(SearchBrowsePage {
                root_id,
                query: normalized_query,
                offset,
                total: 0,
                context_total,
                assets: Vec::new(),
            });
        };
        let total = self.scoped_search_count(
            root_id,
            scope.collection_id,
            scope.filter,
            folder_like.as_deref(),
            &fts_query,
        )?;
        let query_limit = sqlite_usize(limit.max(1), "search limit")?;
        let query_offset = sqlite_usize(offset, "search offset")?;
        let search_sql = format!(
            "WITH scoped AS (
               SELECT locations.location_id AS location_id,
                      ROW_NUMBER() OVER (
                        ORDER BY
                          CASE WHEN ?5 IS NULL THEN 0 ELSE (
                            SELECT items.position FROM collection_items AS items
                            WHERE items.collection_id = ?5 AND items.asset_id = assets.id
                          ) END,
                          {order}
                      ) - 1 AS layout_index
               FROM asset_locations locations
               JOIN assets ON assets.id = locations.asset_id
               WHERE locations.root_id = ?1
                 AND locations.path_key_verified = 1
                 AND assets.missing = 0 AND locations.file_action_missing = 0
                 AND (?2 IS NULL OR assets.rating >= ?2)
                 AND (?3 = 0 OR assets.favorite = 1)
                 AND (?4 IS NULL OR assets.label = ?4)
                 AND (?5 IS NULL OR EXISTS (
                   SELECT 1 FROM collection_items AS items
                   WHERE items.collection_id = ?5 AND items.asset_id = assets.id
                 ))
                 AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')
             )
             SELECT
               assets.id,
               locations.root_id,
               COALESCE(roots.path_display, roots.path),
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
                   AND cache.source_location_id = locations.location_id
                   AND cache.source_file_id_key IS locations.file_id_key
                   AND cache.source_byte_size = locations.byte_size
                   AND cache.source_modified_at = locations.modified_at
                   AND instr(cache.relative_path, '/decoder-2/') > 0
                 ORDER BY ABS(cache.lod - 160), cache.created_at DESC
                 LIMIT 1
               ) AS preview_cache_path,
               locations.location_id,
               canvas_node.x,
               canvas_node.y,
               canvas_node.width,
               canvas_node.height,
               scoped.layout_index
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             JOIN scoped ON scoped.location_id = locations.location_id
             JOIN assets ON assets.id = locations.asset_id
             JOIN roots ON roots.id = locations.root_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards canvas_board
               ON canvas_board.root_id = locations.root_id AND canvas_board.is_default = 1
             LEFT JOIN board_legacy_locations legacy
               ON legacy.board_id = canvas_board.id AND legacy.location_id = locations.location_id
             LEFT JOIN board_nodes canvas_node
               ON canvas_node.id = legacy.node_id AND canvas_node.node_kind = 'asset'
             WHERE asset_search MATCH ?7
             ORDER BY bm25(asset_search), locations.relative_path COLLATE NOCASE, assets.id
             LIMIT ?8 OFFSET ?9",
            order = browse_order_sql(scope.sort)
        );
        let mut statement = self.connection.prepare_cached(&search_sql)?;
        let rows = statement.query_map(
            params![
                root_id,
                scope.filter.minimum_rating,
                scope.filter.favorite_only,
                scope.filter.label.as_deref(),
                scope.collection_id,
                folder_like,
                fts_query,
                query_limit,
                query_offset,
            ],
            |row| {
                let stored = stored_browse_asset_from_row(row, 0)?;
                let layout_index = row.get::<_, i64>(24)?;
                Ok((stored, layout_index))
            },
        )?;
        let mut assets = Vec::new();
        for row in rows {
            let (stored, layout_index) = row?;
            assets.push(SearchBrowseAssetRecord {
                layout_index: usize::try_from(layout_index).map_err(|_| CatalogError::IntegerOverflow {
                    field: "search layout index",
                })?,
                asset: stored.try_into_browse_asset()?,
            });
        }

        Ok(SearchBrowsePage {
            root_id,
            query: normalized_query,
            offset,
            total,
            context_total,
            assets,
        })
    }

    fn scoped_browse_count(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        folder_like: Option<&str>,
    ) -> Result<usize, CatalogError> {
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_locations locations
             JOIN assets ON assets.id = locations.asset_id
             WHERE locations.root_id = ?1
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "search context total",
        })
    }

    fn scoped_search_count(
        &self,
        root_id: Uuid,
        collection_id: Option<Uuid>,
        filter: &BrowseClassificationFilter,
        folder_like: Option<&str>,
        fts_query: &str,
    ) -> Result<usize, CatalogError> {
        let total_i64 = self.connection.query_row(
            "SELECT COUNT(*)
             FROM asset_search
             JOIN asset_locations locations INDEXED BY asset_locations_root_search_idx
               ON locations.root_id = ?1 AND locations.asset_id_search = asset_search.asset_id
             JOIN assets ON assets.id = locations.asset_id
             WHERE asset_search MATCH ?7
               AND locations.path_key_verified = 1
               AND assets.missing = 0 AND locations.file_action_missing = 0
               AND (?2 IS NULL OR assets.rating >= ?2)
               AND (?3 = 0 OR assets.favorite = 1)
               AND (?4 IS NULL OR assets.label = ?4)
               AND (?5 IS NULL OR EXISTS (
                 SELECT 1 FROM collection_items AS items
                 WHERE items.collection_id = ?5 AND items.asset_id = assets.id
               ))
               AND (?6 IS NULL OR replace(locations.relative_path, char(92), '/') LIKE ?6 ESCAPE '\\')",
            params![
                root_id,
                filter.minimum_rating,
                filter.favorite_only,
                filter.label.as_deref(),
                collection_id,
                folder_like,
                fts_query,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(total_i64).map_err(|_| CatalogError::IntegerOverflow {
            field: "search total",
        })
    }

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

fn upsert_search_note_in_transaction(
    transaction: &Transaction<'_>,
    asset_id: Uuid,
    note: &str,
) -> Result<(), CatalogError> {
    let asset_id_text = asset_id.to_string();
    let updated = transaction.execute(
        "UPDATE asset_search SET metadata = ?2 WHERE asset_id = ?1",
        params![asset_id_text, note],
    )?;
    if updated > 0 {
        return Ok(());
    }
    let (file_name, path): (String, String) = transaction
        .query_row(
            "SELECT COALESCE(relative_path_display, relative_path),
                    COALESCE(relative_path_display, relative_path)
             FROM asset_locations
             WHERE asset_id = ?1 AND path_key_verified = 1
             ORDER BY location_id
             LIMIT 1",
            [asset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or_else(|| (String::new(), String::new()));
    transaction.execute(
        "INSERT INTO asset_search (asset_id, file_name, path, tags, metadata)
         VALUES (?1, ?2, ?3, '', ?4)",
        params![asset_id_text, file_name, path, note],
    )?;
    Ok(())
}

fn load_file_type_generation_root(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    generation: Uuid,
) -> Result<NativePathKey, CatalogError> {
    let root_key = transaction
        .query_row(
            "SELECT roots.path_key
             FROM roots
             JOIN root_scan_state AS state ON state.root_id = roots.id
             WHERE roots.id = ?1
               AND roots.path_key_verified = 1
               AND state.last_completed_scan_id = ?2",
            params![root_id, generation],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?
        .ok_or(CatalogError::FileTypeScanGenerationStale { root_id, generation })?;
    let root_key = NativePathKey::from_blob(root_key)?;
    if root_key.kind() != NativePathKind::Absolute {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    Ok(root_key)
}

fn decode_file_type_candidate_row(
    row: &rusqlite::Row<'_>,
    root_id: Uuid,
    root_path: &Path,
) -> Result<FileTypeDetectionCandidate, CatalogError> {
    let location_id = row.get::<_, Uuid>(0)?;
    let relative_path_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(1)?)?;
    if relative_path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let file_id = NativeFileIdKey::try_from_blob(&row.get::<_, Vec<u8>>(2)?)?;
    let byte_size = strict_u64(row.get::<_, i64>(3)?)?;
    let modified_seconds = row.get::<_, i64>(4)?;
    let modified_nanoseconds =
        u32::try_from(row.get::<_, i64>(5)?).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let fingerprint =
        FileTypeSourceFingerprint::new(file_id, byte_size, modified_seconds, modified_nanoseconds)
            .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let claimed_extension = claimed_extension_for_relative_path(&relative_path_key)?;
    let relative_path = relative_path_key.to_path_buf()?;
    let absolute_path = NativePathKey::from_absolute_path(&root_path.join(relative_path))?;
    Ok(FileTypeDetectionCandidate {
        root_id,
        location_id,
        absolute_path,
        relative_path_key,
        fingerprint,
        claimed_extension,
    })
}

fn decode_file_type_cache_row(
    row: &rusqlite::Row<'_>,
    start: usize,
    candidate: &FileTypeDetectionCandidate,
    expected_descriptor: &DetectorDescriptor,
) -> Result<Option<StoredFileTypeDetection>, CatalogError> {
    let Some(root_id) = row.get::<_, Option<Uuid>>(start)? else {
        return Ok(None);
    };
    let relative_path_key = NativePathKey::from_blob(row.get::<_, Vec<u8>>(start + 1)?)?;
    let claimed_extension = row.get::<_, Option<String>>(start + 2)?;
    let file_id = NativeFileIdKey::try_from_blob(&row.get::<_, Vec<u8>>(start + 3)?)?;
    let fingerprint = FileTypeSourceFingerprint::new(
        file_id,
        strict_u64(row.get::<_, i64>(start + 4)?)?,
        row.get(start + 5)?,
        u32::try_from(row.get::<_, i64>(start + 6)?).map_err(|_| CatalogError::MalformedFileTypeDetection)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let descriptor = DetectorDescriptor::new(
        row.get::<_, String>(start + 7)?,
        row.get::<_, String>(start + 8)?,
        row.get::<_, String>(start + 9)?,
        row.get::<_, String>(start + 10)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let label = row.get::<_, String>(start + 11)?;
    let mime_type = row.get::<_, String>(start + 12)?;
    let group = row.get::<_, String>(start + 13)?;
    let score_parts = u32::try_from(row.get::<_, i64>(start + 14)?)
        .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let score =
        ConfidenceScore::from_parts(score_parts).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    let decision = detection_decision_from_storage_code(&row.get::<_, String>(start + 15)?)?;
    let extension_assessment = extension_assessment_from_storage_code(&row.get::<_, String>(start + 16)?)?;
    FileTypeCandidate::new(
        label.clone(),
        mime_type.clone(),
        group.clone(),
        score,
        decision,
        std::iter::empty::<String>(),
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if (decision == DetectionDecision::GenericFallback || claimed_extension.is_none())
        && extension_assessment != ExtensionAssessment::Inconclusive
    {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let created_at_ms = row.get::<_, i64>(start + 17)?;
    let updated_at_ms = row.get::<_, i64>(start + 18)?;
    if updated_at_ms < created_at_ms {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let current = root_id == candidate.root_id
        && relative_path_key == candidate.relative_path_key
        && claimed_extension.as_deref() == candidate.claimed_extension()
        && fingerprint == candidate.fingerprint
        && descriptor == *expected_descriptor;
    if !current {
        return Ok(None);
    }
    Ok(Some(StoredFileTypeDetection {
        root_id,
        location_id: candidate.location_id,
        descriptor,
        label,
        mime_type,
        group,
        score,
        decision,
        extension_assessment,
        created_at_ms,
        updated_at_ms,
    }))
}

fn load_publishable_file_type_location(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    generation: Uuid,
    location_id: Uuid,
) -> Result<Option<(NativePathKey, FileTypeSourceFingerprint)>, CatalogError> {
    let row = transaction
        .query_row(
            "SELECT locations.relative_path_key, locations.file_id_key, locations.byte_size,
                    locations.modified_at_seconds, locations.modified_at_nanoseconds
             FROM asset_locations AS locations
             JOIN root_scan_state AS state ON state.root_id = locations.root_id
             WHERE locations.root_id = ?1
               AND locations.location_id = ?2
               AND locations.path_key_verified = 1
               AND locations.relative_path_key IS NOT NULL
               AND locations.file_id_key IS NOT NULL
               AND locations.modified_at_seconds IS NOT NULL
               AND locations.modified_at_nanoseconds IS NOT NULL
               AND state.last_completed_scan_id = ?3",
            params![root_id, location_id, generation],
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
        .optional()?;
    let Some((relative_path_key, file_id, byte_size, modified_seconds, modified_nanoseconds)) = row else {
        return Ok(None);
    };
    let relative_path_key = NativePathKey::from_blob(relative_path_key)?;
    if relative_path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let fingerprint = FileTypeSourceFingerprint::new(
        NativeFileIdKey::try_from_blob(&file_id)?,
        strict_u64(byte_size)?,
        modified_seconds,
        u32::try_from(modified_nanoseconds).map_err(|_| CatalogError::MalformedFileTypeDetection)?,
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    Ok(Some((relative_path_key, fingerprint)))
}

fn claimed_extension_for_relative_path(path_key: &NativePathKey) -> Result<Option<String>, CatalogError> {
    if path_key.kind() != NativePathKind::Relative {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    let path = path_key.to_path_buf()?;
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    if !file_name.is_ascii() {
        return Ok(None);
    }
    let normalized = file_name.to_ascii_lowercase();
    let dot_count = normalized.bytes().filter(|byte| *byte == b'.').count();
    if dot_count != 1 || normalized.starts_with('.') || normalized.ends_with('.') {
        return Ok(None);
    }
    // Until the detector contract carries all suffix alternatives, known compound archives and
    // every multi-dot basename fail closed instead of manufacturing a false mismatch.
    if matches!(normalized.as_str(), "tar.gz" | "tar.bz2" | "tar.xz" | "tar.zst") {
        return Ok(None);
    }
    let extension = normalized
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .ok_or(CatalogError::MalformedFileTypeDetection)?;
    let probe_score = ConfidenceScore::from_parts(0).map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if FileTypeCandidate::new(
        "extension-probe",
        "application/octet-stream",
        "unknown",
        probe_score,
        DetectionDecision::GenericFallback,
        [extension],
    )
    .is_err()
    {
        return Ok(None);
    }
    Ok(Some(extension.to_owned()))
}

fn validate_file_type_result(result: &DetectedFileType) -> Result<(), CatalogError> {
    FileTypeCandidate::new(
        result.label.clone(),
        result.mime_type.clone(),
        result.group.clone(),
        result.score,
        result.decision,
        std::iter::empty::<String>(),
    )
    .map_err(|_| CatalogError::MalformedFileTypeDetection)?;
    if result.decision == DetectionDecision::GenericFallback
        && result.extension_assessment != ExtensionAssessment::Inconclusive
    {
        return Err(CatalogError::MalformedFileTypeDetection);
    }
    Ok(())
}

const fn detection_decision_storage_code(decision: DetectionDecision) -> &'static str {
    match decision {
        DetectionDecision::Trusted => "trusted",
        DetectionDecision::GenericFallback => "generic_fallback",
    }
}

fn detection_decision_from_storage_code(code: &str) -> Result<DetectionDecision, CatalogError> {
    match code {
        "trusted" => Ok(DetectionDecision::Trusted),
        "generic_fallback" => Ok(DetectionDecision::GenericFallback),
        _ => Err(CatalogError::MalformedFileTypeDetection),
    }
}

const fn extension_assessment_storage_code(assessment: ExtensionAssessment) -> &'static str {
    match assessment {
        ExtensionAssessment::Match => "match",
        ExtensionAssessment::Mismatch => "mismatch",
        ExtensionAssessment::Inconclusive => "inconclusive",
    }
}

fn extension_assessment_from_storage_code(code: &str) -> Result<ExtensionAssessment, CatalogError> {
    match code {
        "match" => Ok(ExtensionAssessment::Match),
        "mismatch" => Ok(ExtensionAssessment::Mismatch),
        "inconclusive" => Ok(ExtensionAssessment::Inconclusive),
        _ => Err(CatalogError::MalformedFileTypeDetection),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RenameCatalogCommitBoundary {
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
fn commit_published_rename_with_hook(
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

fn stage_rename_catalogue_target(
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

fn user_rename_operation_from_row(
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

fn strict_hash(bytes: Vec<u8>) -> Result<[u8; 32], CatalogError> {
    bytes.try_into().map_err(|_| CatalogError::MalformedRenameJournal)
}

const fn decode_cursor_hex_nibble(byte: u8) -> Result<u8, CatalogError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(CatalogError::InvalidRenameOperationQuery),
    }
}

fn strict_u64(value: i64) -> Result<u64, CatalogError> {
    u64::try_from(value).map_err(|_| CatalogError::MalformedRenameJournal)
}

fn strict_usize(value: i64) -> Result<usize, CatalogError> {
    usize::try_from(value).map_err(|_| CatalogError::MalformedRenameJournal)
}

fn strict_native_timestamp(seconds: i64, nanoseconds: i64) -> Result<NativeTimestamp, CatalogError> {
    let nanoseconds = u32::try_from(nanoseconds).map_err(|_| CatalogError::MalformedRenameJournal)?;
    NativeTimestamp::new(seconds, nanoseconds).ok_or(CatalogError::MalformedRenameJournal)
}

fn timestamp_to_milliseconds(timestamp: NativeTimestamp) -> Result<i64, CatalogError> {
    timestamp
        .seconds()
        .checked_mul(1_000)
        .and_then(|milliseconds| milliseconds.checked_add(i64::from(timestamp.nanoseconds() / 1_000_000)))
        .ok_or(CatalogError::IntegerOverflow {
            field: "rename source modified timestamp",
        })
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

#[derive(Debug)]
struct StoredBrowseAsset {
    asset_id: Uuid,
    location_key: Uuid,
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
    canvas_x: Option<f64>,
    canvas_y: Option<f64>,
    canvas_width: Option<f64>,
    canvas_height: Option<f64>,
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
        location_key: row.get(start + 19)?,
        canvas_x: row.get(start + 20)?,
        canvas_y: row.get(start + 21)?,
        canvas_width: row.get(start + 22)?,
        canvas_height: row.get(start + 23)?,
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
        let canvas_rect = match (
            self.canvas_x,
            self.canvas_y,
            self.canvas_width,
            self.canvas_height,
        ) {
            (None, None, None, None) => None,
            (Some(x), Some(y), Some(width), Some(height)) => Some(CanvasRect::new(x, y, width, height)?),
            _ => return Err(CatalogError::InvalidCanvasRect),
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
            location_key: self.location_key,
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
            canvas_rect,
        })
    }
}

fn resolve_scan_root_in_transaction(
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

fn refresh_reconciled_search_documents(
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

fn bump_source_search_revision(connection: &Connection, asset_id: Uuid) -> Result<(), CatalogError> {
    connection.execute(
        "UPDATE source_queries SET revision = revision + 1 WHERE id IN (
           SELECT members.query_id FROM source_query_members members
           JOIN asset_locations locations ON locations.root_id = members.root_id
           WHERE locations.asset_id = ?1
         )",
        [asset_id],
    )?;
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

fn catalog_open_lock_path(database_path: &Path) -> PathBuf {
    let mut path = database_path.as_os_str().to_os_string();
    path.push(".open-lock");
    PathBuf::from(path)
}

fn acquire_catalog_open_lock(database_path: &Path) -> Result<File, CatalogError> {
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(catalog_open_lock_path(database_path))?;
    FileExt::lock_exclusive(&lock_file)?;
    Ok(lock_file)
}

fn configure_connection(connection: &Connection, enable_wal: bool) -> Result<(), CatalogError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    source_query::configure_query_functions(connection)?;
    board_spatial::configure_functions(connection)?;
    connection.create_scalar_function(
        "atlas_claimed_extension",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            let path_key = NativePathKey::from_blob(context.get::<Vec<u8>>(0)?)
                .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))?;
            claimed_extension_for_relative_path(&path_key)
                .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))
        },
    )?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA wal_autocheckpoint = 1000;",
    )?;

    if enable_wal {
        let journal_mode: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !journal_mode.eq_ignore_ascii_case("wal") {
            let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        }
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

const BOARD_NODE_SOURCE_SQL: &str = "INSERT INTO board_node_sources
         SELECT ?1, l.asset_id, l.location_id, l.root_id, r.path_key, l.relative_path_key,
                l.file_id_key, l.byte_size, l.modified_at_seconds, l.modified_at_nanoseconds,
                l.relative_path_display, a.media_type, a.width, a.height
         FROM asset_locations l JOIN roots r ON r.id = l.root_id JOIN assets a ON a.id = l.asset_id
         WHERE l.location_id = ?2
         ON CONFLICT(node_id) DO UPDATE SET
           original_asset_id = excluded.original_asset_id,
           original_location_id = excluded.original_location_id,
           original_root_id = excluded.original_root_id,
           root_path_key = excluded.root_path_key,
           relative_path_key = excluded.relative_path_key,
           file_id_key = excluded.file_id_key,
           byte_size = excluded.byte_size,
           modified_at_seconds = excluded.modified_at_seconds,
           modified_at_nanoseconds = excluded.modified_at_nanoseconds,
           relative_path_display = excluded.relative_path_display,
           media_type = excluded.media_type,
           image_width = excluded.image_width,
           image_height = excluded.image_height";

// The migrated and newly written Canvas nodes share the same private recovery evidence.
fn record_board_node_source(
    transaction: &Transaction<'_>,
    node_id: Uuid,
    location_id: Uuid,
) -> Result<(), CatalogError> {
    let changed = transaction.execute(BOARD_NODE_SOURCE_SQL, params![node_id, location_id])?;
    if changed != 1 {
        return Err(CatalogError::AssetLocationNotFound);
    }
    Ok(())
}

fn apply_migrations(connection: &mut Connection, enable_fts5: bool) -> Result<(), CatalogError> {
    apply_migrations_with_hook(connection, enable_fts5, &mut |_| Ok(()))
}

fn apply_migrations_with_hook(
    connection: &mut Connection,
    enable_fts5: bool,
    hook: &mut dyn FnMut(NativePathMigrationStep) -> Result<(), CatalogError>,
) -> Result<(), CatalogError> {
    if migrations_are_complete(connection, enable_fts5)? {
        return Ok(());
    }
    apply_migrations_before_moodboard(connection, enable_fts5, hook)?;
    apply_migration(
        connection,
        MOODBOARD_MIGRATION_VERSION,
        include_str!("../migrations/0022_moodboard_documents.sql"),
    )?;
    apply_migration(
        connection,
        BOARD_OPERATIONS_MIGRATION_VERSION,
        include_str!("../migrations/0023_board_operations.sql"),
    )?;
    apply_migration(
        connection,
        BOARD_SPATIAL_MIGRATION_VERSION,
        include_str!("../migrations/0024_board_spatial_index.sql"),
    )?;
    apply_migration(
        connection,
        BOARD_GEOMETRY_HISTORY_MIGRATION_VERSION,
        include_str!("../migrations/0025_board_geometry_history.sql"),
    )?;
    apply_migration(
        connection,
        BOARD_SIZE_HISTORY_MIGRATION_VERSION,
        include_str!("../migrations/0026_board_size_history.sql"),
    )?;
    apply_migration(
        connection,
        BOARD_PRESENCE_HISTORY_MIGRATION_VERSION,
        include_str!("../migrations/0027_board_presence_history.sql"),
    )?;
    apply_migration(
        connection,
        VIEWER_SESSION_MIGRATION_VERSION,
        include_str!("../migrations/0028_viewer_session.sql"),
    )
}

fn apply_migrations_before_moodboard(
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
    apply_migration(
        connection,
        LOCATION_OWNER_INDEX_MIGRATION_VERSION,
        include_str!("../migrations/0009_asset_location_owner_index.sql"),
    )?;
    apply_migration(
        connection,
        CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        include_str!("../migrations/0010_cache_source_fingerprint.sql"),
    )?;
    apply_migration(
        connection,
        RENAME_JOURNAL_MIGRATION_VERSION,
        include_str!("../migrations/0011_rename_journal.sql"),
    )?;
    apply_migration(
        connection,
        RENAME_LINEAGE_MIGRATION_VERSION,
        include_str!("../migrations/0012_rename_lineage.sql"),
    )?;
    apply_migration(
        connection,
        SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        include_str!("../migrations/0013_scan_source_fingerprint.sql"),
    )?;
    apply_migration(
        connection,
        FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
        include_str!("../migrations/0014_file_type_detection_cache.sql"),
    )?;
    apply_migration(
        connection,
        CANVAS_BOARDS_MIGRATION_VERSION,
        include_str!("../migrations/0015_canvas_boards.sql"),
    )?;
    apply_migration(
        connection,
        SCAN_SCOPE_MIGRATION_VERSION,
        include_str!("../migrations/0016_scan_scope.sql"),
    )?;
    apply_migration(
        connection,
        SOURCE_QUERY_MIGRATION_VERSION,
        include_str!("../migrations/0017_source_queries.sql"),
    )?;
    apply_migration(
        connection,
        SOURCE_SELECTION_MIGRATION_VERSION,
        include_str!("../migrations/0018_source_selection_state.sql"),
    )?;
    apply_migration(
        connection,
        FILE_LOCATION_AVAILABILITY_MIGRATION_VERSION,
        include_str!("../migrations/0019_file_location_availability.sql"),
    )?;
    apply_migration(
        connection,
        RENAME_SOURCE_OWNERSHIP_MIGRATION_VERSION,
        include_str!("../migrations/0020_rename_source_ownership.sql"),
    )?;
    apply_migration(
        connection,
        TRASH_JOURNAL_MIGRATION_VERSION,
        include_str!("../migrations/0021_trash_journal.sql"),
    )?;

    Ok(())
}

#[cfg(test)]
fn open_v21_fixture(config: &CatalogStoreConfig) -> Result<CatalogStore, CatalogError> {
    let mut connection = Connection::open(&config.database_path)?;
    configure_connection(&connection, config.enable_wal)?;
    apply_migrations_before_moodboard(&mut connection, config.enable_fts5, &mut |_| Ok(()))?;
    Ok(CatalogStore {
        connection,
        fts5_enabled: config.enable_fts5,
        viewer_session_cache: viewer_session::ValidationCache::default(),
    })
}

#[cfg(test)]
fn open_v22_fixture(config: &CatalogStoreConfig) -> Result<CatalogStore, CatalogError> {
    let mut store = open_v21_fixture(config)?;
    apply_migration(
        &mut store.connection,
        MOODBOARD_MIGRATION_VERSION,
        include_str!("../migrations/0022_moodboard_documents.sql"),
    )?;
    Ok(store)
}

#[cfg(test)]
fn open_v23_fixture(config: &CatalogStoreConfig) -> Result<CatalogStore, CatalogError> {
    let mut store = open_v22_fixture(config)?;
    apply_migration(
        &mut store.connection,
        BOARD_OPERATIONS_MIGRATION_VERSION,
        include_str!("../migrations/0023_board_operations.sql"),
    )?;
    Ok(store)
}

fn migrations_are_complete(connection: &Connection, enable_fts5: bool) -> Result<bool, CatalogError> {
    let migration_table_exists = connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM sqlite_master
           WHERE type = 'table' AND name = 'schema_migrations'
         )",
        [],
        |row| row.get::<_, i64>(0),
    )? != 0;
    if !migration_table_exists {
        return Ok(false);
    }
    let (newest_version, applied_count) = connection.query_row(
        "SELECT COALESCE(MAX(version), 0),
                COUNT(CASE WHEN version BETWEEN 1 AND ?1
                           AND (?2 = 1 OR version <> ?3) THEN 1 END)
         FROM schema_migrations",
        params![
            CURRENT_SCHEMA_VERSION,
            bool_as_integer(enable_fts5),
            FTS5_MIGRATION_VERSION,
        ],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
    )?;
    if newest_version > CURRENT_SCHEMA_VERSION {
        return Err(CatalogError::UnsupportedSchemaVersion {
            found: newest_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    let expected_count = CURRENT_SCHEMA_VERSION - i64::from(!enable_fts5);
    Ok(applied_count == expected_count)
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
        let directory_file_id_key = if verified {
            match probe_path(Path::new(&legacy_path)) {
                Ok(NativeFileIdProbe::Supported(key)) => Some(key),
                Ok(NativeFileIdProbe::Unsupported(_)) | Err(_) => None,
            }
        } else {
            None
        };
        transaction.execute(
            "UPDATE roots
             SET path_key = ?2,
                 path_display = ?3,
                 path_key_verified = ?4,
                 directory_file_id_key = ?5
             WHERE id = ?1",
            params![
                root_id,
                key.as_ref().filter(|_| verified).map(NativePathKey::as_blob),
                legacy_path,
                bool_as_integer(verified),
                directory_file_id_key.as_ref().map(NativeFileIdKey::as_blob),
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

fn normalized_collection_name(name: &str) -> Result<String, CatalogError> {
    let normalized = name.trim();
    let character_count = normalized.chars().count();
    if character_count == 0
        || character_count > MAX_COLLECTION_NAME_CHARS
        || normalized.chars().any(char::is_control)
    {
        return Err(CatalogError::InvalidCollectionName);
    }
    Ok(normalized.to_owned())
}

fn require_manual_collection(transaction: &Transaction<'_>, collection_id: Uuid) -> Result<(), CatalogError> {
    let exists = transaction
        .query_row(
            "SELECT 1 FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(CatalogError::ManualCollectionNotFound(collection_id))
    }
}

fn require_manual_collection_on_connection(
    connection: &Connection,
    collection_id: Uuid,
) -> Result<(), CatalogError> {
    let exists = connection
        .query_row(
            "SELECT 1 FROM collections WHERE id = ?1 AND kind = 'manual'",
            [collection_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(CatalogError::ManualCollectionNotFound(collection_id))
    }
}

fn verify_collection_location_request(
    transaction: &Transaction<'_>,
    root_id: Uuid,
    requested_count: usize,
) -> Result<(), CatalogError> {
    let resolved_count = transaction.query_row(
        "SELECT COUNT(*)
         FROM requested_collection_locations AS requested
         JOIN asset_locations AS locations ON locations.location_id = requested.location_id
         WHERE locations.root_id = ?1 AND locations.path_key_verified = 1",
        [root_id],
        |row| row.get::<_, i64>(0),
    )?;
    if resolved_count == sqlite_usize(requested_count, "manual collection location count")? {
        Ok(())
    } else {
        Err(CatalogError::AssetLocationNotFound)
    }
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

fn native_root_storage_key(root_id: Uuid) -> String {
    format!("native-root:{root_id}")
}

#[cfg(test)]
mod tests {
    use super::{
        AssetClassificationUpdate, AssetLocationRecord, AssetRecord, BROWSE_MIGRATION_VERSION,
        BrowseAssetRecord, BrowseClassificationFilter, BrowsePage, BrowseSort, BrowseSortDirection,
        BrowseSortField, CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION, CANVAS_BOARDS_MIGRATION_VERSION,
        CORE_MIGRATION_VERSION, CURRENT_SCHEMA_VERSION, CacheEntryRecord, CanvasRect, CatalogError,
        CatalogStore, CatalogStoreConfig, FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
        FTS5_MIGRATION_VERSION, FileTypeDetectionPublishStatus, LOCATION_OWNER_INDEX_MIGRATION_VERSION,
        MAX_ASSET_NOTE_CHARS, NativePathMigrationStep, OpenOptions, RENAME_JOURNAL_MIGRATION_VERSION,
        RENAME_LINEAGE_MIGRATION_VERSION, RootRecord, SCAN_LEASE_MIGRATION_VERSION,
        SCAN_SCOPE_MIGRATION_VERSION, SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
        SNAPSHOT_STAGING_MIGRATION_VERSION, SOURCE_QUERY_MIGRATION_VERSION, SearchBrowseScope,
        SearchDocument, UserRenameOperation, UserRenameOperationAction, UserRenameOperationCursor,
        acquire_catalog_open_lock, apply_migration, apply_migrations_with_hook, apply_native_path_migration,
        apply_snapshot_staging_migration, catalog_open_lock_path, claimed_extension_for_relative_path,
        configure_connection,
    };
    #[cfg(unix)]
    use super::{ReconciliationError, RenameCatalogCommitBoundary, commit_published_rename_with_hook};
    use atlas_file_type_core::{
        ConfidenceScore, DetectionCancellation, DetectionDecision, DetectorDescriptor, DetectorErrorKind,
        FakeDetectionResponse, FakeFileTypeDetector, FileTypeCandidate, FileTypeDetectionOutcome,
        FileTypeDetectionRequest, FileTypeDetectionRunner, FileTypeDetectionRunnerConfig,
    };
    use atlas_geometry_core::{GeometryEdit, NormalizedRect};
    use atlas_library_scanner::{ObservedPath, ScanReport, ScannedAsset};
    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
    #[cfg(unix)]
    use atlas_native_file_id::{NativeFileIdProbe, probe_path};
    use atlas_native_path_key::NativePathKey;
    #[cfg(unix)]
    use atlas_rename_core::{
        NativeTimestamp, PreparedRenameEntry, PreparedRenameOperation, RenameFingerprint, RenameJournalError,
        TransitionKind,
    };
    use atlas_rename_core::{RenameEntryState, RenameOperationLineage, RenameOperationState};
    use fs2::FileExt;
    use rusqlite::{Connection, OptionalExtension, params};
    #[cfg(unix)]
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;
    use uuid::Uuid;

    fn test_absolute_root(name: &str) -> PathBuf {
        #[cfg(windows)]
        {
            Path::new(r"C:\").join(name)
        }
        #[cfg(not(windows))]
        {
            Path::new("/").join(name)
        }
    }

    fn browse_location_key(
        store: &CatalogStore,
        root_id: Uuid,
        asset_id: Uuid,
    ) -> Result<Uuid, CatalogError> {
        store
            .list_browse_assets(root_id, 0, 10)?
            .assets
            .into_iter()
            .find(|asset| asset.asset_id == asset_id)
            .map(|asset| asset.location_key)
            .ok_or(CatalogError::AssetNotFound(asset_id))
    }

    #[test]
    fn set_asset_missing_updates_only_an_existing_row() -> Result<(), CatalogError> {
        let store = CatalogStore::open_in_memory(false)?;
        let asset_id = Uuid::new_v4();
        store.upsert_asset(&test_asset(asset_id))?;
        assert!(store.set_asset_missing(asset_id, true, 10)?);
        assert!(store.set_asset_missing(asset_id, false, 11)?);
        assert!(!store.set_asset_missing(Uuid::new_v4(), true, 12)?);
        Ok(())
    }

    #[test]
    fn most_recent_library_root_tracks_the_latest_completed_scan() -> Result<(), CatalogError> {
        let store = CatalogStore::open_in_memory(false)?;
        assert_eq!(store.most_recent_library_root()?, None);

        let first = RootRecord {
            id: Uuid::new_v4(),
            path: test_absolute_root("recent-first"),
            volume_id: None,
            created_at: 1,
        };
        let second = RootRecord {
            id: Uuid::new_v4(),
            path: test_absolute_root("recent-second"),
            volume_id: None,
            created_at: 2,
        };
        store.upsert_root(&first)?;
        store.upsert_root(&second)?;
        store.connection.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
             ) VALUES (?1, 10, 20, 1, 0), (?2, 20, 30, 1, 0)",
            params![first.id, second.id],
        )?;

        assert_eq!(
            store.most_recent_library_root()?,
            Some(super::RecentLibraryRoot {
                id: second.id,
                path: second.path.clone(),
            })
        );
        store.connection.execute(
            "UPDATE root_scan_state SET last_scan_completed_at = 40 WHERE root_id = ?1",
            [first.id],
        )?;
        assert_eq!(
            store.most_recent_library_root()?,
            Some(super::RecentLibraryRoot {
                id: first.id,
                path: first.path.clone(),
            })
        );
        assert_eq!(
            store.recent_library_roots(2)?,
            vec![
                super::LibraryRootSummary {
                    id: first.id,
                    path: first.path,
                    total: 0,
                },
                super::LibraryRootSummary {
                    id: second.id,
                    path: second.path,
                    total: 0,
                },
            ]
        );
        assert!(store.recent_library_roots(0)?.is_empty());
        Ok(())
    }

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

    fn insert_rename_operation(
        connection: &Connection,
        operation_id: Uuid,
        root_id: Uuid,
        state: RenameOperationState,
    ) -> Result<(), rusqlite::Error> {
        insert_rename_operation_with_lineage(
            connection,
            operation_id,
            root_id,
            state,
            RenameOperationLineage::Forward,
        )
    }

    fn insert_v11_rename_operation(
        connection: &Connection,
        operation_id: Uuid,
        root_id: Uuid,
        state: RenameOperationState,
    ) -> Result<(), rusqlite::Error> {
        connection.execute(
            "INSERT INTO rename_operations (
               operation_id, root_id, plan_hash, analysis_hash, state, entry_count,
               revision, failure_code, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 0, NULL, 10, 10)",
            params![
                operation_id,
                root_id,
                vec![0x11_u8; 32],
                vec![0x22_u8; 32],
                state.storage_code(),
            ],
        )?;
        Ok(())
    }

    fn insert_rename_operation_with_lineage(
        connection: &Connection,
        operation_id: Uuid,
        root_id: Uuid,
        state: RenameOperationState,
        lineage: RenameOperationLineage,
    ) -> Result<(), rusqlite::Error> {
        connection.execute(
            "INSERT INTO rename_operations (
               operation_id, root_id, operation_kind, parent_operation_id,
               plan_hash, analysis_hash, state, entry_count,
               revision, failure_code, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 0, NULL, 10, 10)",
            params![
                operation_id,
                root_id,
                lineage.storage_code(),
                lineage.parent_operation_id(),
                vec![0x11_u8; 32],
                vec![0x22_u8; 32],
                state.storage_code(),
            ],
        )?;
        Ok(())
    }

    fn prepare_v11_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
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
        apply_native_path_migration(&mut connection, &mut |_| Ok(()))?;
        apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
        apply_migration(
            &mut connection,
            LOCATION_OWNER_INDEX_MIGRATION_VERSION,
            include_str!("../migrations/0009_asset_location_owner_index.sql"),
        )?;
        apply_migration(
            &mut connection,
            CACHE_SOURCE_FINGERPRINT_MIGRATION_VERSION,
            include_str!("../migrations/0010_cache_source_fingerprint.sql"),
        )?;
        apply_migration(
            &mut connection,
            RENAME_JOURNAL_MIGRATION_VERSION,
            include_str!("../migrations/0011_rename_journal.sql"),
        )?;
        Ok(connection)
    }

    fn prepare_v12_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
        let mut connection = prepare_v11_catalog(database_path)?;
        apply_migration(
            &mut connection,
            RENAME_LINEAGE_MIGRATION_VERSION,
            include_str!("../migrations/0012_rename_lineage.sql"),
        )?;
        Ok(connection)
    }

    fn prepare_v13_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
        let mut connection = prepare_v12_catalog(database_path)?;
        apply_migration(
            &mut connection,
            SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
            include_str!("../migrations/0013_scan_source_fingerprint.sql"),
        )?;
        Ok(connection)
    }

    pub fn prepare_v14_catalog(database_path: &Path) -> Result<Connection, CatalogError> {
        let mut connection = prepare_v13_catalog(database_path)?;
        apply_migration(
            &mut connection,
            FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
            include_str!("../migrations/0014_file_type_detection_cache.sql"),
        )?;
        Ok(connection)
    }

    fn insert_rename_entry(
        connection: &Connection,
        operation_id: Uuid,
        state: RenameEntryState,
    ) -> Result<(), rusqlite::Error> {
        connection.execute(
            "INSERT INTO rename_entries (
               operation_id, entry_index, publish_order, asset_id, location_id,
               source_path_key, target_path_key, staging_path_key, source_file_id_key,
               source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
               transition_kind, depends_on_location_id, cycle_ordinal, state, updated_at_ms
             ) VALUES (
               ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04',
               5, 6, 7, 'rename', NULL, NULL, ?4, 10
             )",
            params![
                operation_id,
                Uuid::from_u128(operation_id.as_u128().wrapping_add(1)),
                Uuid::from_u128(operation_id.as_u128().wrapping_add(2)),
                state.storage_code(),
            ],
        )?;
        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the redacted-history fixture makes every persisted status field explicit"
    )]
    fn insert_user_rename_operation(
        connection: &Connection,
        operation_id: Uuid,
        root_id: Uuid,
        state: RenameOperationState,
        entry_state: RenameEntryState,
        lineage: RenameOperationLineage,
        revision: u64,
        created_at_ms: i64,
        updated_at_ms: i64,
        failure_code: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        connection.execute(
            "INSERT INTO rename_operations (
               operation_id, root_id, operation_kind, parent_operation_id,
               plan_hash, analysis_hash, state, entry_count,
               revision, failure_code, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10, ?11)",
            params![
                operation_id,
                root_id,
                lineage.storage_code(),
                lineage.parent_operation_id(),
                vec![0x11_u8; 32],
                vec![0x22_u8; 32],
                state.storage_code(),
                i64::try_from(revision)?,
                failure_code,
                created_at_ms,
                updated_at_ms,
            ],
        )?;
        let has_post_fingerprint = matches!(
            entry_state,
            RenameEntryState::Published | RenameEntryState::Catalogued | RenameEntryState::Completed
        );
        connection.execute(
            "INSERT INTO rename_entries (
               operation_id, entry_index, publish_order, asset_id, location_id,
               source_path_key, target_path_key, staging_path_key, source_file_id_key,
               source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
               transition_kind, depends_on_location_id, cycle_ordinal, state,
               post_file_id_key, post_byte_size, post_modified_at_seconds,
               post_modified_at_nanoseconds, failure_code, updated_at_ms
             ) VALUES (
               ?1, 0, 0, ?2, ?3, ?4, ?5, ?6, X'04',
               5, 6, 7, 'rename', NULL, NULL, ?7,
               ?8, ?9, ?10, ?11, NULL, ?12
             )",
            params![
                operation_id,
                Uuid::from_u128(operation_id.as_u128().wrapping_add(1)),
                Uuid::from_u128(operation_id.as_u128().wrapping_add(2)),
                b"/private/source-name.jpg".as_slice(),
                b"/private/target-name.jpg".as_slice(),
                b"/private/staging-name.jpg".as_slice(),
                entry_state.storage_code(),
                has_post_fingerprint.then_some(vec![0x44_u8]),
                has_post_fingerprint.then_some(50_i64),
                has_post_fingerprint.then_some(60_i64),
                has_post_fingerprint.then_some(70_i64),
                updated_at_ms,
            ],
        )?;
        Ok(())
    }

    fn required_user_rename_operation(
        store: &CatalogStore,
        root_id: Uuid,
        operation_id: Uuid,
    ) -> Result<UserRenameOperation, CatalogError> {
        store
            .rename_operation_status(root_id, operation_id)?
            .ok_or(CatalogError::MalformedRenameJournal)
    }

    #[test]
    fn user_rename_history_is_root_scoped_and_stably_paginated() -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let root_id = Uuid::from_u128(0x100);
        let other_root_id = Uuid::from_u128(0x200);
        let newest_high_id = Uuid::from_u128(0x330);
        let newest_low_id = Uuid::from_u128(0x320);
        let oldest_id = Uuid::from_u128(0x310);
        let other_root_operation_id = Uuid::from_u128(0x400);
        for (operation_id, operation_root_id, revision, created_at_ms, updated_at_ms) in [
            (newest_low_id, root_id, 3, 30, 35),
            (oldest_id, root_id, 4, 20, 21),
            (other_root_operation_id, other_root_id, 5, 40, 41),
            (newest_high_id, root_id, 6, 30, 31),
        ] {
            insert_user_rename_operation(
                &store.connection,
                operation_id,
                operation_root_id,
                RenameOperationState::Completed,
                RenameEntryState::Completed,
                RenameOperationLineage::Forward,
                revision,
                created_at_ms,
                updated_at_ms,
                None,
            )?;
        }

        let first_page = store.list_user_rename_operations(root_id, None, 2)?;
        assert_eq!(
            first_page
                .operations
                .iter()
                .map(|operation| operation.operation_id)
                .collect::<Vec<_>>(),
            vec![newest_high_id, newest_low_id]
        );
        assert_eq!(first_page.operations[0].revision, 6);
        let cursor = first_page
            .next_cursor
            .ok_or(CatalogError::MalformedRenameJournal)?;
        let cursor_token = cursor.encode_token();
        assert_eq!(
            UserRenameOperationCursor::decode_token(root_id, &cursor_token)?,
            cursor
        );
        assert!(matches!(
            UserRenameOperationCursor::decode_token(other_root_id, &cursor_token),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        for malformed in [
            "",
            "ivr2_0000",
            "ivr1_00",
            "ivr1_zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        ] {
            assert!(matches!(
                UserRenameOperationCursor::decode_token(root_id, malformed),
                Err(CatalogError::InvalidRenameOperationQuery)
            ));
        }
        for malformed_cursor in [
            UserRenameOperationCursor {
                root_id,
                created_at_ms: -1,
                operation_id: newest_low_id,
            },
            UserRenameOperationCursor {
                root_id,
                created_at_ms: 30,
                operation_id: Uuid::nil(),
            },
        ] {
            assert!(matches!(
                UserRenameOperationCursor::decode_token(root_id, &malformed_cursor.encode_token()),
                Err(CatalogError::InvalidRenameOperationQuery)
            ));
            assert!(matches!(
                store.list_user_rename_operations(root_id, Some(malformed_cursor), 1),
                Err(CatalogError::InvalidRenameOperationQuery)
            ));
        }

        // Checkpoint timestamps are mutable. Moving the unseen operation after page one must not
        // make it disappear because the cursor is based on immutable creation evidence.
        store.connection.execute(
            "UPDATE rename_operations SET updated_at_ms = 100 WHERE operation_id = ?1",
            [oldest_id],
        )?;
        let second_page = store.list_user_rename_operations(root_id, Some(cursor), 2)?;
        assert_eq!(second_page.operations.len(), 1);
        assert_eq!(second_page.operations[0].operation_id, oldest_id);
        assert_eq!(second_page.operations[0].updated_at_ms, 100);
        assert!(second_page.next_cursor.is_none());

        assert!(
            store
                .rename_operation_status(other_root_id, newest_high_id)?
                .is_none()
        );
        assert_eq!(
            required_user_rename_operation(&store, root_id, newest_high_id)?.operation_id,
            newest_high_id
        );
        assert!(matches!(
            store.list_user_rename_operations(root_id, None, 0),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        assert!(matches!(
            store.list_user_rename_operations(root_id, None, 101),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        assert!(matches!(
            store.list_user_rename_operations(other_root_id, Some(cursor), 1),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        assert!(matches!(
            store.rename_operation_status(Uuid::nil(), newest_high_id),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        assert!(matches!(
            store.rename_operation_status(root_id, Uuid::nil()),
            Err(CatalogError::InvalidRenameOperationQuery)
        ));
        Ok(())
    }

    #[test]
    fn user_rename_history_derives_only_safe_actions() -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let completed_root_id = Uuid::from_u128(0x500);
        let completed_forward_id = Uuid::from_u128(0x510);
        insert_user_rename_operation(
            &store.connection,
            completed_forward_id,
            completed_root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Forward,
            7,
            10,
            20,
            None,
        )?;
        assert_eq!(
            required_user_rename_operation(&store, completed_root_id, completed_forward_id)?.action,
            UserRenameOperationAction::Undo
        );
        let completed_undo_id = Uuid::from_u128(0x520);
        insert_user_rename_operation(
            &store.connection,
            completed_undo_id,
            completed_root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Undo {
                parent_operation_id: completed_forward_id,
            },
            8,
            30,
            40,
            None,
        )?;
        assert_eq!(
            required_user_rename_operation(&store, completed_root_id, completed_forward_id)?.action,
            UserRenameOperationAction::None
        );
        assert_eq!(
            required_user_rename_operation(&store, completed_root_id, completed_undo_id)?.action,
            UserRenameOperationAction::None
        );

        for (index, (state, entry_state, expected_action, failure_code)) in [
            (
                RenameOperationState::Prepared,
                RenameEntryState::Planned,
                UserRenameOperationAction::Resume,
                None,
            ),
            (
                RenameOperationState::Staging,
                RenameEntryState::Staged,
                UserRenameOperationAction::Resume,
                None,
            ),
            (
                RenameOperationState::Publishing,
                RenameEntryState::Published,
                UserRenameOperationAction::Resume,
                None,
            ),
            (
                RenameOperationState::CatalogPending,
                RenameEntryState::Catalogued,
                UserRenameOperationAction::Resume,
                None,
            ),
            (
                RenameOperationState::RollingBack,
                RenameEntryState::RollingBack,
                UserRenameOperationAction::Resume,
                None,
            ),
            (
                RenameOperationState::NeedsAttention,
                RenameEntryState::NeedsAttention,
                UserRenameOperationAction::ReviewRoot,
                Some("recovery_conflict"),
            ),
            (
                RenameOperationState::Staging,
                RenameEntryState::Staged,
                UserRenameOperationAction::None,
                Some("private_failure"),
            ),
            (
                RenameOperationState::Staging,
                RenameEntryState::NeedsAttention,
                UserRenameOperationAction::None,
                None,
            ),
            (
                RenameOperationState::Cancelled,
                RenameEntryState::Cancelled,
                UserRenameOperationAction::None,
                None,
            ),
            (
                RenameOperationState::RolledBack,
                RenameEntryState::RolledBack,
                UserRenameOperationAction::None,
                None,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let root_id = Uuid::from_u128(0x600 + index as u128);
            let operation_id = Uuid::from_u128(0x700 + index as u128);
            insert_user_rename_operation(
                &store.connection,
                operation_id,
                root_id,
                state,
                entry_state,
                RenameOperationLineage::Forward,
                index as u64,
                50,
                60,
                failure_code,
            )?;
            let status = required_user_rename_operation(&store, root_id, operation_id)?;
            assert_eq!(status.action, expected_action, "unexpected action for {state:?}");
            let redacted_debug = format!("{status:?}");
            assert!(!redacted_debug.contains("private_failure"));
            assert!(!redacted_debug.contains("source-name"));
            assert!(!redacted_debug.contains("target-name"));
        }

        Ok(())
    }

    #[test]
    fn cancelled_or_rolled_back_undo_does_not_block_a_new_undo() -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        for (terminal_child_state, child_entry_state) in [
            (RenameOperationState::Cancelled, RenameEntryState::Cancelled),
            (RenameOperationState::RolledBack, RenameEntryState::RolledBack),
        ] {
            let root_id = Uuid::new_v4();
            let parent_operation_id = Uuid::new_v4();
            insert_user_rename_operation(
                &store.connection,
                parent_operation_id,
                root_id,
                RenameOperationState::Completed,
                RenameEntryState::Completed,
                RenameOperationLineage::Forward,
                1,
                70,
                80,
                None,
            )?;
            let child_operation_id = Uuid::new_v4();
            insert_user_rename_operation(
                &store.connection,
                child_operation_id,
                root_id,
                terminal_child_state,
                child_entry_state,
                RenameOperationLineage::Undo { parent_operation_id },
                1,
                90,
                100,
                None,
            )?;
            assert_eq!(
                required_user_rename_operation(&store, root_id, parent_operation_id)?.action,
                UserRenameOperationAction::Undo
            );
        }
        Ok(())
    }

    #[test]
    fn migrated_legacy_rename_history_is_visible_but_not_actionable() -> Result<(), Box<dyn std::error::Error>>
    {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("legacy-history.sqlite3");
        let root_id = Uuid::new_v4();
        let operation_id = Uuid::new_v4();
        {
            let connection = prepare_v11_catalog(&database_path)?;
            insert_v11_rename_operation(
                &connection,
                operation_id,
                root_id,
                RenameOperationState::Completed,
            )?;
            insert_rename_entry(&connection, operation_id, RenameEntryState::Completed)?;
            connection.execute(
                "UPDATE rename_entries
                 SET post_file_id_key = X'04', post_byte_size = 5,
                     post_modified_at_seconds = 6, post_modified_at_nanoseconds = 7
                 WHERE operation_id = ?1",
                [operation_id],
            )?;
        }
        let store = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        let status = required_user_rename_operation(&store, root_id, operation_id)?;
        assert_eq!(status.lineage, RenameOperationLineage::Legacy);
        assert_eq!(status.action, UserRenameOperationAction::None);
        assert_eq!(status.revision, 0);
        Ok(())
    }

    #[test]
    fn user_rename_history_fails_closed_on_duplicate_or_malformed_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let duplicate_root_id = Uuid::new_v4();
        let parent_operation_id = Uuid::new_v4();
        insert_user_rename_operation(
            &store.connection,
            parent_operation_id,
            duplicate_root_id,
            RenameOperationState::Completed,
            RenameEntryState::Completed,
            RenameOperationLineage::Forward,
            1,
            10,
            20,
            None,
        )?;
        store
            .connection
            .execute_batch("DROP INDEX rename_operations_live_undo_parent_unique;")?;
        for created_at_ms in [30, 40] {
            insert_user_rename_operation(
                &store.connection,
                Uuid::new_v4(),
                duplicate_root_id,
                RenameOperationState::Completed,
                RenameEntryState::Completed,
                RenameOperationLineage::Undo { parent_operation_id },
                1,
                created_at_ms,
                created_at_ms + 1,
                None,
            )?;
        }
        assert!(matches!(
            store.rename_operation_status(duplicate_root_id, parent_operation_id),
            Err(CatalogError::MalformedRenameJournal)
        ));

        let mismatch_root_id = Uuid::new_v4();
        let mismatch_operation_id = Uuid::new_v4();
        insert_user_rename_operation(
            &store.connection,
            mismatch_operation_id,
            mismatch_root_id,
            RenameOperationState::Prepared,
            RenameEntryState::Published,
            RenameOperationLineage::Forward,
            0,
            50,
            60,
            None,
        )?;
        assert!(matches!(
            store.rename_operation_status(mismatch_root_id, mismatch_operation_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(matches!(
            store.list_user_rename_operations(mismatch_root_id, None, 10),
            Err(CatalogError::MalformedRenameJournal)
        ));

        let invalid_failure_root_id = Uuid::new_v4();
        let invalid_failure_operation_id = Uuid::new_v4();
        insert_user_rename_operation(
            &store.connection,
            invalid_failure_operation_id,
            invalid_failure_root_id,
            RenameOperationState::NeedsAttention,
            RenameEntryState::NeedsAttention,
            RenameOperationLineage::Forward,
            1,
            70,
            80,
            Some("Not/A-Stable-Code"),
        )?;
        assert!(matches!(
            store.rename_operation_status(invalid_failure_root_id, invalid_failure_operation_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        Ok(())
    }

    #[cfg(unix)]
    pub fn prepared_operation_for_single_location(
        store: &CatalogStore,
        _directory: &Path,
        operation_id: Uuid,
        created_at_ms: i64,
    ) -> Result<PreparedRenameOperation, Box<dyn std::error::Error>> {
        let page = legacy_v16_browse_fixture(
            store,
            store.connection.query_row(
                "SELECT id FROM roots ORDER BY created_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )?,
        )?;
        let asset = page.assets.first().ok_or("missing test asset")?;
        let source_path = store
            .resolve_native_location(asset.asset_id, asset.location_key)?
            .path;
        let parent = source_path.parent().ok_or("source has no parent")?;
        let source_key = NativePathKey::from_absolute_path(&source_path)?;
        let target_key = NativePathKey::from_absolute_path(&parent.join("after.png"))?;
        let staging_key = NativePathKey::from_absolute_path(&parent.join(".iv-rename-stage-0001"))?;
        let probe = match probe_path(&source_path)? {
            NativeFileIdProbe::Supported(file_id) => file_id,
            NativeFileIdProbe::Unsupported(_) => return Err("native file ID unavailable".into()),
        };
        let modified_at_ms = store.connection.query_row(
            "SELECT modified_at FROM asset_locations WHERE location_id = ?1",
            [asset.location_key],
            |row| row.get::<_, i64>(0),
        )?;
        let timestamp = NativeTimestamp::new(
            modified_at_ms.div_euclid(1_000),
            u32::try_from(modified_at_ms.rem_euclid(1_000))? * 1_000_000,
        )
        .ok_or("invalid timestamp")?;
        let fingerprint = RenameFingerprint::new(probe, std::fs::metadata(source_path)?.len(), timestamp);
        let entry = PreparedRenameEntry::new(
            asset.asset_id,
            asset.location_key,
            source_key,
            target_key,
            staging_key,
            fingerprint,
            TransitionKind::Rename,
            None,
            None,
            0,
        );
        Ok(PreparedRenameOperation::new(
            operation_id,
            asset.root_id,
            [0x31; 32],
            [0x42; 32],
            created_at_ms,
            vec![entry],
        )?)
    }

    #[cfg(unix)]
    fn rename_journal_store_fixture() -> Result<(tempfile::TempDir, CatalogStore), Box<dyn std::error::Error>>
    {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        ImageBuffer::from_pixel(7, 5, Rgba([11_u8, 23, 37, 255]))
            .save_with_format(directory.path().join("before.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        Ok((directory, store))
    }

    #[cfg(unix)]
    fn checkpoint_operation_to_catalog_pending(
        store: &mut CatalogStore,
        operation: &PreparedRenameOperation,
    ) -> Result<u64, CatalogError> {
        store.prepare_rename_operation(operation)?;
        let mut revision = store.transition_rename_operation(
            operation.operation_id(),
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            101,
            None,
        )?;
        for (entry_index, entry) in operation.entries().iter().enumerate() {
            revision = store.checkpoint_rename_entry(
                operation.operation_id(),
                entry_index,
                revision,
                RenameOperationState::Staging,
                RenameEntryState::Planned,
                RenameEntryState::Staged,
                102,
                None,
                None,
            )?;
            let _ = entry;
        }
        revision = store.transition_rename_operation(
            operation.operation_id(),
            revision,
            RenameOperationState::Staging,
            RenameOperationState::Publishing,
            103,
            None,
        )?;
        for (entry_index, entry) in operation.entries().iter().enumerate() {
            revision = store.checkpoint_rename_entry(
                operation.operation_id(),
                entry_index,
                revision,
                RenameOperationState::Publishing,
                RenameEntryState::Staged,
                RenameEntryState::Published,
                104,
                Some(entry.source_fingerprint()),
                None,
            )?;
        }
        store.transition_rename_operation(
            operation.operation_id(),
            revision,
            RenameOperationState::Publishing,
            RenameOperationState::CatalogPending,
            105,
            None,
        )
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_round_trips_and_checkpoints_optimistically()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation_id = Uuid::new_v4();
        let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
        store.prepare_rename_operation(&operation)?;
        assert_eq!(
            store.rename_operation_plan_hash(operation_id)?,
            Some(operation.plan_hash())
        );
        assert_eq!(store.rename_operation_plan_hash(Uuid::new_v4())?, None);
        assert_eq!(
            store.rename_operation_location_ids(operation.root_id(), operation_id)?,
            Some(vec![operation.entries()[0].location_id()])
        );
        assert_eq!(
            store.rename_operation_location_ids(Uuid::new_v4(), operation_id)?,
            None
        );
        assert_eq!(
            store.rename_operation_location_ids(operation.root_id(), Uuid::new_v4())?,
            None
        );

        let loaded = store.load_unresolved_rename_operations()?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].operation_id, operation_id);
        assert_eq!(loaded[0].state, RenameOperationState::Prepared);
        assert_eq!(loaded[0].revision, 0);
        assert_eq!(loaded[0].entries.len(), 1);
        assert_eq!(loaded[0].entries[0].state, RenameEntryState::Planned);
        assert_eq!(
            loaded[0].entries[0].source_path,
            *operation.entries()[0].source_path()
        );

        let revision = store.transition_rename_operation(
            operation_id,
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            101,
            None,
        )?;
        assert_eq!(revision, 1);
        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            102,
            None,
            None,
        )?;
        assert_eq!(revision, 2);
        assert!(matches!(
            store.checkpoint_rename_entry(
                operation_id,
                0,
                revision,
                RenameOperationState::Staging,
                RenameEntryState::Planned,
                RenameEntryState::Staged,
                103,
                None,
                None,
            ),
            Err(CatalogError::RenameCheckpointConflict { .. })
        ));

        let loaded = store.load_unresolved_rename_operations()?;
        assert_eq!(loaded[0].revision, 2);
        assert_eq!(loaded[0].entries[0].state, RenameEntryState::Staged);
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_requires_post_fingerprint_and_finishes_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation_id = Uuid::new_v4();
        let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
        store.prepare_rename_operation(&operation)?;
        let revision = store.transition_rename_operation(
            operation_id,
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            101,
            None,
        )?;
        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            102,
            None,
            None,
        )?;
        let revision = store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Staging,
            RenameOperationState::Publishing,
            103,
            None,
        )?;
        assert!(matches!(
            store.checkpoint_rename_entry(
                operation_id,
                0,
                revision,
                RenameOperationState::Publishing,
                RenameEntryState::Staged,
                RenameEntryState::Published,
                104,
                None,
                None,
            ),
            Err(CatalogError::RenameJournal(
                RenameJournalError::MissingPostFingerprint
            ))
        ));
        let source = operation.entries()[0].source_fingerprint();
        let changed = RenameFingerprint::new(
            source.file_id().clone(),
            source.byte_size() + 1,
            source.modified_at(),
        );
        assert!(matches!(
            store.checkpoint_rename_entry(
                operation_id,
                0,
                revision,
                RenameOperationState::Publishing,
                RenameEntryState::Staged,
                RenameEntryState::Published,
                104,
                Some(&changed),
                None,
            ),
            Err(CatalogError::RenameJournal(
                RenameJournalError::PostFingerprintChanged
            ))
        ));
        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            104,
            Some(source),
            None,
        )?;
        let revision = store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Publishing,
            RenameOperationState::CatalogPending,
            105,
            None,
        )?;
        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::CatalogPending,
            RenameEntryState::Published,
            RenameEntryState::Catalogued,
            106,
            None,
            None,
        )?;
        assert_eq!(
            store.transition_rename_operation(
                operation_id,
                revision,
                RenameOperationState::CatalogPending,
                RenameOperationState::Completed,
                107,
                None,
            )?,
            7
        );
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        let states = store.connection.query_row(
            "SELECT operations.state, entries.state FROM rename_operations AS operations
             JOIN rename_entries AS entries USING(operation_id) WHERE operations.operation_id = ?1",
            [operation_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        assert_eq!(states, ("completed".to_owned(), "completed".to_owned()));
        let evidence = store
            .completed_rename_operation_evidence(operation_id)?
            .ok_or("completed rename evidence missing")?;
        assert_eq!(evidence.lineage, RenameOperationLineage::Forward);
        assert_eq!(evidence.entries.len(), 1);
        assert_eq!(evidence.entries[0].state, RenameEntryState::Completed);
        assert_eq!(evidence.entries[0].post_fingerprint.as_ref(), Some(source));

        store.connection.execute(
            "UPDATE rename_entries
             SET post_file_id_key = NULL, post_byte_size = NULL,
                 post_modified_at_seconds = NULL, post_modified_at_nanoseconds = NULL
             WHERE operation_id = ?1",
            [operation_id],
        )?;
        assert!(matches!(
            store.completed_rename_operation_evidence(operation_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_catalog_commit_preserves_identity_edits_cache_and_search_metadata()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let entry = &operation.entries()[0];
        store.update_asset_classification(entry.asset_id(), 5, true, Some("yellow"), 20)?;
        store.rotate_asset(entry.asset_id(), true, 21)?;
        store.replace_search_document(&SearchDocument {
            asset_id: entry.asset_id(),
            file_name: "before.png".to_owned(),
            path: "before.png".to_owned(),
            tags: "keep-catalog-tag".to_owned(),
            metadata: "keep-catalog-note".to_owned(),
        })?;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "rename-catalog-preview".to_owned(),
            asset_id: entry.asset_id(),
            representation: "preview".to_owned(),
            lod: 320,
            geometry_revision: 1,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("previews/rename-catalog.rgba"),
            byte_size: 64,
            source_location_key: Some(entry.location_id()),
            source_file_id_key: Some(entry.source_fingerprint().file_id().clone()),
            source_byte_size: Some(entry.source_fingerprint().byte_size()),
            source_modified_at_ms: Some(super::timestamp_to_milliseconds(
                entry.source_fingerprint().modified_at(),
            )?),
            last_accessed_at: 21,
            created_at: 21,
        })?;
        let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;

        let completed_revision = store.commit_published_rename(operation.operation_id(), revision, 106)?;

        assert_eq!(completed_revision, revision + 1);
        assert!(store.load_unresolved_rename_operations()?.is_empty());
        let page = store.list_browse_assets(operation.root_id(), 0, 10)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].asset_id, entry.asset_id());
        assert_eq!(page.assets[0].location_key, entry.location_id());
        assert_eq!(page.assets[0].relative_path, "after.png");
        assert_eq!(page.assets[0].rating, 5);
        assert!(page.assets[0].favorite);
        assert_eq!(page.assets[0].quarter_turns, 1);
        assert!(store.cache_entry_is_current(
            entry.asset_id(),
            entry.location_id(),
            "preview",
            Path::new("previews/rename-catalog.rgba"),
        )?);
        assert_eq!(
            store.connection.query_row(
                "SELECT modified_at_seconds, modified_at_nanoseconds
                 FROM asset_locations WHERE location_id = ?1",
                [entry.location_id()],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
            )?,
            (
                entry.source_fingerprint().modified_at().seconds(),
                entry.source_fingerprint().modified_at().nanoseconds()
            )
        );
        assert_eq!(store.search_asset_ids("keep", 10)?, [entry.asset_id()]);
        assert_eq!(
            store.connection.query_row(
                "SELECT file_name, path, tags, metadata FROM asset_search WHERE asset_id = ?1",
                [entry.asset_id().to_string()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                )),
            )?,
            (
                "after.png".to_owned(),
                "after.png".to_owned(),
                "keep-catalog-tag".to_owned(),
                "keep-catalog-note".to_owned(),
            )
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT operations.state, operations.revision, entries.state
                 FROM rename_operations AS operations
                 JOIN rename_entries AS entries USING(operation_id)
                 WHERE operations.operation_id = ?1",
                [operation.operation_id()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                )),
            )?,
            (
                "completed".to_owned(),
                i64::try_from(completed_revision)?,
                "completed".to_owned()
            )
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[cfg(unix)]
    fn add_overlapping_rename_alias(
        store: &CatalogStore,
        directory: &Path,
        entry: &PreparedRenameEntry,
    ) -> Result<(Uuid, Uuid, String), Box<dyn std::error::Error>> {
        let canonical = directory.canonicalize()?;
        let parent = canonical.parent().ok_or("fixture parent missing")?;
        let relative = canonical.file_name().ok_or("fixture leaf missing")?;
        let relative = Path::new(relative).join("before.png");
        let relative_key = NativePathKey::from_relative_path(&relative)?;
        let root_id = Uuid::new_v4();
        let location_id = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root_id,
            path: parent.to_path_buf(),
            volume_id: None,
            created_at: 1,
        })?;
        store.connection.execute(
            "INSERT INTO asset_locations (
              location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
              file_id_key, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search,
              modified_at_seconds, modified_at_nanoseconds
             ) SELECT ?1, asset_id, ?2, ?3, ?4, ?3, file_id_key, path_key_verified, byte_size, modified_at,
                      last_seen_at, asset_id_search, modified_at_seconds, modified_at_nanoseconds
               FROM asset_locations WHERE location_id = ?5",
            params![
                location_id,
                root_id,
                relative_key.display_lossy(),
                relative_key.as_blob(),
                entry.location_id()
            ],
        )?;
        Ok((root_id, location_id, relative_key.display_lossy()))
    }

    #[cfg(unix)]
    #[test]
    fn rename_catalog_commit_rolls_back_every_internal_boundary() -> Result<(), Box<dyn std::error::Error>> {
        let boundaries = [
            RenameCatalogCommitBoundary::EvidenceStaged,
            RenameCatalogCommitBoundary::NativeKeysReleased,
            RenameCatalogCommitBoundary::LocationsUpdated,
            RenameCatalogCommitBoundary::SearchRefreshed,
            RenameCatalogCommitBoundary::EntriesCatalogued,
            RenameCatalogCommitBoundary::OperationCompleted,
        ];
        for boundary in boundaries {
            let (directory, mut store) = rename_journal_store_fixture()?;
            let operation =
                prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
            let (_, alias_id, alias_before) =
                add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
            let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
            let mut reached = false;
            let result = commit_published_rename_with_hook(
                &mut store.connection,
                true,
                operation.operation_id(),
                revision,
                106,
                &mut |current| {
                    if current == boundary {
                        reached = true;
                        return Err(CatalogError::RenameTargetCatalogConflict);
                    }
                    Ok(())
                },
            );
            assert!(matches!(result, Err(CatalogError::RenameTargetCatalogConflict)));
            assert!(reached);
            assert_eq!(store.connection.query_row(
                "SELECT relative_path_display, path_key_verified FROM asset_locations WHERE location_id = ?1",
                [alias_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )?, (alias_before, true));
            assert_eq!(
                store.connection.query_row(
                    "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                    [operation.entries()[0].location_id()],
                    |row| row.get::<_, String>(0),
                )?,
                "before.png"
            );
            assert_eq!(
                store.connection.query_row(
                    "SELECT operations.state, operations.revision, entries.state
                     FROM rename_operations AS operations
                     JOIN rename_entries AS entries USING(operation_id)
                     WHERE operations.operation_id = ?1",
                    [operation.operation_id()],
                    |row| Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    )),
                )?,
                (
                    "catalog_pending".to_owned(),
                    i64::try_from(revision)?,
                    "published".to_owned(),
                )
            );
            assert!(foreign_key_check_is_clean(&store.connection)?);
            store.quick_check()?;
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_catalog_commit_rejects_a_contradictory_alias_without_partial_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let (_, alias_id, alias_before) =
            add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
        store.connection.execute(
            "UPDATE asset_locations SET byte_size = byte_size + 1 WHERE location_id = ?1",
            [alias_id],
        )?;
        let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
        assert!(
            matches!(store.commit_published_rename(operation.operation_id(), revision, 106),
            Err(CatalogError::RenameSourceChanged { location_id }) if location_id == alias_id)
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [alias_id],
                |row| row.get::<_, String>(0)
            )?,
            alias_before
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [operation.entries()[0].location_id()],
                |row| row.get::<_, String>(0)
            )?,
            "before.png"
        );
        assert_eq!(
            store.load_unresolved_rename_operations()?[0].state,
            RenameOperationState::CatalogPending
        );
        store.quick_check()?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_catalog_commit_checks_target_conflicts_in_an_alias_root()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let (alias_root, alias_id, alias_before) =
            add_overlapping_rename_alias(&store, directory.path(), &operation.entries()[0])?;
        let after = Path::new(&alias_before).with_file_name("after.png");
        let after_key = NativePathKey::from_relative_path(&after)?;
        let conflict_id = Uuid::new_v4();
        store.connection.execute(
            "INSERT INTO asset_locations (
              location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
              file_id_key, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search
             ) SELECT ?1, asset_id, ?2, ?3, ?4, ?3, file_id_key, 1, byte_size, modified_at, last_seen_at, asset_id_search
               FROM asset_locations WHERE location_id = ?5",
            params![conflict_id, alias_root, after_key.display_lossy(), after_key.as_blob(), alias_id],
        )?;
        let revision = checkpoint_operation_to_catalog_pending(&mut store, &operation)?;
        assert!(matches!(
            store.commit_published_rename(operation.operation_id(), revision, 106),
            Err(CatalogError::RenameTargetCatalogConflict)
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [alias_id],
                |row| row.get::<_, String>(0)
            )?,
            alias_before
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [conflict_id],
                |row| row.get::<_, String>(0)
            )?,
            after_key.display_lossy()
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT relative_path_display FROM asset_locations WHERE location_id = ?1",
                [operation.entries()[0].location_id()],
                |row| row.get::<_, String>(0)
            )?,
            "before.png"
        );
        store.quick_check()?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_fences_every_operation_phase_boundary() -> Result<(), Box<dyn std::error::Error>>
    {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation_id = Uuid::new_v4();
        let operation = prepared_operation_for_single_location(&store, directory.path(), operation_id, 100)?;
        store.prepare_rename_operation(&operation)?;

        let revision = store.transition_rename_operation(
            operation_id,
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            101,
            None,
        )?;
        assert!(matches!(
            store.transition_rename_operation(
                operation_id,
                revision,
                RenameOperationState::Staging,
                RenameOperationState::Publishing,
                102,
                None,
            ),
            Err(CatalogError::RenameCheckpointConflict { .. })
        ));
        assert!(matches!(
            store.checkpoint_rename_entry(
                operation_id,
                0,
                revision,
                RenameOperationState::Staging,
                RenameEntryState::Planned,
                RenameEntryState::Published,
                102,
                Some(operation.entries()[0].source_fingerprint()),
                None,
            ),
            Err(CatalogError::RenameJournal(
                RenameJournalError::InvalidEntryTransition
            ))
        ));
        let stored = store.connection.query_row(
            "SELECT state, revision FROM rename_operations WHERE operation_id = ?1",
            [operation_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )?;
        assert_eq!(stored, ("staging".to_owned(), 1));

        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Staging,
            RenameEntryState::Planned,
            RenameEntryState::Staged,
            103,
            None,
            None,
        )?;
        let revision = store.transition_rename_operation(
            operation_id,
            revision,
            RenameOperationState::Staging,
            RenameOperationState::Publishing,
            104,
            None,
        )?;
        assert!(matches!(
            store.transition_rename_operation(
                operation_id,
                revision,
                RenameOperationState::Publishing,
                RenameOperationState::CatalogPending,
                105,
                None,
            ),
            Err(CatalogError::RenameCheckpointConflict { .. })
        ));
        assert!(matches!(
            store.checkpoint_rename_entry(
                operation_id,
                0,
                revision,
                RenameOperationState::Publishing,
                RenameEntryState::Staged,
                RenameEntryState::Catalogued,
                105,
                None,
                None,
            ),
            Err(CatalogError::RenameJournal(
                RenameJournalError::InvalidEntryTransition
            ))
        ));
        let stored = store.connection.query_row(
            "SELECT state, revision FROM rename_operations WHERE operation_id = ?1",
            [operation_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )?;
        assert_eq!(stored, ("publishing".to_owned(), 3));

        let revision = store.checkpoint_rename_entry(
            operation_id,
            0,
            revision,
            RenameOperationState::Publishing,
            RenameEntryState::Staged,
            RenameEntryState::Published,
            106,
            Some(operation.entries()[0].source_fingerprint()),
            None,
        )?;
        assert_eq!(
            store.transition_rename_operation(
                operation_id,
                revision,
                RenameOperationState::Publishing,
                RenameOperationState::CatalogPending,
                107,
                None,
            )?,
            5
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_rolls_back_stale_source_and_excludes_active_root()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let first = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        store.prepare_rename_operation(&first)?;
        let second = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?;
        assert!(matches!(
            store.prepare_rename_operation(&second),
            Err(CatalogError::Sqlite(_))
        ));
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM rename_operations", [], |row| row
                    .get::<_, i64>(0))?,
            1
        );

        store.transition_rename_operation(
            first.operation_id(),
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Cancelled,
            102,
            None,
        )?;
        assert_eq!(
            store.connection.query_row(
                "SELECT state FROM rename_entries WHERE operation_id = ?1",
                [first.operation_id()],
                |row| row.get::<_, String>(0),
            )?,
            "cancelled"
        );
        let stale = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?;
        store.connection.execute(
            "UPDATE asset_locations SET byte_size = byte_size + 1 WHERE location_id = ?1",
            [stale.entries()[0].location_id()],
        )?;
        assert!(matches!(
            store.prepare_rename_operation(&stale),
            Err(CatalogError::RenameSourceChanged { .. })
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM rename_operations WHERE operation_id = ?1",
                [stale.operation_id()],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_journal_rejects_invalid_undo_parent_lineage_before_insert()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let forward = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let root_id = forward.root_id();

        let missing_parent = Uuid::new_v4();
        let missing_child =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?
                .with_undo_parent(missing_parent)?;
        assert!(matches!(
            store.prepare_rename_operation(&missing_child),
            Err(CatalogError::RenameUndoParentInvalid)
        ));

        let cross_root_parent = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            cross_root_parent,
            Uuid::new_v4(),
            RenameOperationState::Completed,
            RenameOperationLineage::Forward,
        )?;
        let cross_root_child =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 102)?
                .with_undo_parent(cross_root_parent)?;
        assert!(matches!(
            store.prepare_rename_operation(&cross_root_child),
            Err(CatalogError::RenameUndoParentInvalid)
        ));

        let cancelled_parent = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            cancelled_parent,
            root_id,
            RenameOperationState::Cancelled,
            RenameOperationLineage::Forward,
        )?;
        let cancelled_parent_child =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?
                .with_undo_parent(cancelled_parent)?;
        assert!(matches!(
            store.prepare_rename_operation(&cancelled_parent_child),
            Err(CatalogError::RenameUndoParentInvalid)
        ));

        let legacy_parent = Uuid::new_v4();
        assert!(
            insert_rename_operation_with_lineage(
                &store.connection,
                legacy_parent,
                root_id,
                RenameOperationState::Completed,
                RenameOperationLineage::Legacy,
            )
            .is_err(),
            "Legacy lineage must remain migration-only"
        );

        let grandparent = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            grandparent,
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Forward,
        )?;
        let undo_parent = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            undo_parent,
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Undo {
                parent_operation_id: grandparent,
            },
        )?;
        let undo_parent_child =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 105)?
                .with_undo_parent(undo_parent)?;
        assert!(matches!(
            store.prepare_rename_operation(&undo_parent_child),
            Err(CatalogError::RenameUndoParentInvalid)
        ));

        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM rename_operations
                 WHERE operation_id IN (?1, ?2, ?3, ?4)",
                params![
                    missing_child.operation_id(),
                    cross_root_child.operation_id(),
                    cancelled_parent_child.operation_id(),
                    undo_parent_child.operation_id(),
                ],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_journal_allows_replacement_of_cancelled_undo_and_blocks_other_duplicates()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let seed = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        let root_id = seed.root_id();
        let parent_operation_id = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            parent_operation_id,
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Forward,
        )?;
        insert_rename_operation_with_lineage(
            &store.connection,
            Uuid::new_v4(),
            root_id,
            RenameOperationState::Cancelled,
            RenameOperationLineage::Undo { parent_operation_id },
        )?;

        let undo = prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 101)?
            .with_undo_parent(parent_operation_id)?;
        store.prepare_rename_operation(&undo)?;
        let loaded = store.load_unresolved_rename_operations()?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[0].lineage,
            RenameOperationLineage::Undo { parent_operation_id }
        );
        assert!(
            store
                .connection
                .execute(
                    "DELETE FROM rename_operations WHERE operation_id = ?1",
                    [parent_operation_id],
                )
                .is_err(),
            "Undo lineage parent deletion must be restricted"
        );

        let duplicate =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 102)?
                .with_undo_parent(parent_operation_id)?;
        assert!(matches!(
            store.prepare_rename_operation(&duplicate),
            Err(CatalogError::RenameUndoAlreadyExists)
        ));

        let second_parent = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            second_parent,
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Forward,
        )?;
        insert_rename_operation_with_lineage(
            &store.connection,
            Uuid::new_v4(),
            root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Undo {
                parent_operation_id: second_parent,
            },
        )?;
        let terminal_duplicate =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 103)?
                .with_undo_parent(second_parent)?;
        assert!(matches!(
            store.prepare_rename_operation(&terminal_duplicate),
            Err(CatalogError::RenameUndoAlreadyExists)
        ));
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_rejects_illegal_transitions_and_corrupt_native_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        store.prepare_rename_operation(&operation)?;
        assert!(matches!(
            store.transition_rename_operation(
                operation.operation_id(),
                0,
                RenameOperationState::Prepared,
                RenameOperationState::Completed,
                101,
                None,
            ),
            Err(CatalogError::RenameJournal(
                RenameJournalError::InvalidOperationTransition
            ))
        ));
        store.connection.execute(
            "UPDATE rename_entries SET staging_path_key = X'01' WHERE operation_id = ?1",
            [operation.operation_id()],
        )?;
        assert!(store.load_unresolved_rename_operations().is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rename_runtime_journal_rejects_a_persisted_phase_entry_mismatch()
    -> Result<(), Box<dyn std::error::Error>> {
        let (directory, mut store) = rename_journal_store_fixture()?;
        let operation =
            prepared_operation_for_single_location(&store, directory.path(), Uuid::new_v4(), 100)?;
        store.prepare_rename_operation(&operation)?;
        store.transition_rename_operation(
            operation.operation_id(),
            0,
            RenameOperationState::Prepared,
            RenameOperationState::Staging,
            101,
            None,
        )?;

        // The schema transition graph deliberately mirrors the coarse Rust graph. Strict runtime
        // rehydration must still reject a journal that bypassed the phase-boundary API.
        store.connection.execute(
            "UPDATE rename_operations SET state = 'publishing', revision = 2, updated_at_ms = 102
             WHERE operation_id = ?1",
            [operation.operation_id()],
        )?;
        assert!(matches!(
            store.load_unresolved_rename_operations(),
            Err(CatalogError::MalformedRenameJournal)
        ));
        Ok(())
    }

    #[test]
    fn rename_runtime_journal_finalizes_an_already_restored_operation()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(false)?;
        let operation_id = Uuid::new_v4();
        insert_rename_operation(
            &store.connection,
            operation_id,
            Uuid::new_v4(),
            RenameOperationState::RollingBack,
        )?;
        insert_rename_entry(&store.connection, operation_id, RenameEntryState::RolledBack)?;
        assert_eq!(
            store.transition_rename_operation(
                operation_id,
                0,
                RenameOperationState::RollingBack,
                RenameOperationState::RolledBack,
                11,
                Some("recovered"),
            )?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT state FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| row.get::<_, String>(0),
            )?,
            "rolled_back"
        );
        Ok(())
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

    pub fn reconcile_directory_snapshot(
        store: &mut CatalogStore,
        root: &Path,
        clock_ms: i64,
    ) -> Result<atlas_library_scanner::ScanCompletion, Box<dyn std::error::Error>> {
        use atlas_library_scanner::ScanOptions;

        reconcile_directory_snapshot_with_options(store, root, clock_ms, ScanOptions::default())
    }

    fn reconcile_directory_snapshot_with_options(
        store: &mut CatalogStore,
        root: &Path,
        clock_ms: i64,
        options: atlas_library_scanner::ScanOptions,
    ) -> Result<atlas_library_scanner::ScanCompletion, Box<dyn std::error::Error>> {
        use atlas_library_scanner::ScanSession;

        let mut session = ScanSession::start(root, options)?;
        store.begin_scan_at_with_depth(
            &session.progress(),
            clock_ms,
            clock_ms.saturating_add(100),
            atlas_library_scanner::ScanDepth::from_recursive(options.recursive),
        )?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, clock_ms.saturating_add(1), clock_ms.saturating_add(101))?;
        }
        let completion = session.finish()?;
        store.complete_scan_at(&completion, clock_ms.saturating_add(2))?;
        Ok(completion)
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
        let root_path = test_absolute_root("benchmark");
        let root_path_key = NativePathKey::from_absolute_path(&root_path)?;
        let assets = (0..asset_count)
            .map(|index| {
                let relative_path = format!("batch/image-{index:06}.jpg");
                let file_name = format!("image-{index:06}.jpg");
                let relative_path_key = NativePathKey::from_relative_path(Path::new(&relative_path))?;
                let absolute_path = root_path.join(&relative_path);
                let absolute_path_display = absolute_path.display().to_string();
                Ok(ScannedAsset {
                    asset_id: Uuid::from_u128(index as u128 + 10),
                    root_id,
                    absolute_path_key: NativePathKey::from_absolute_path(&absolute_path)?,
                    absolute_path_display: absolute_path_display.clone(),
                    relative_path_key,
                    relative_path_display: relative_path.clone(),
                    absolute_path: absolute_path_display,
                    relative_path,
                    file_name,
                    media_type: "image/jpeg".to_owned(),
                    width: 6_000,
                    height: 4_000,
                    byte_size: 2_000_000,
                    modified_at_ms: 1,
                    modified_at_seconds: 0,
                    modified_at_nanoseconds: 1_234_567,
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
                file_id_key: asset.file_id_key.clone(),
                byte_size: asset.byte_size,
                modified_at_ms: asset.modified_at_ms,
                modified_at_seconds: asset.modified_at_seconds,
                modified_at_nanoseconds: asset.modified_at_nanoseconds,
            })
            .collect();
        Ok(ScanReport {
            scan_id: Uuid::from_u128(scan_number),
            root_id,
            root_path_key,
            root_file_id_key: None,
            root_path_display: root_path.display().to_string(),
            root_path: root_path.display().to_string(),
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

    #[test]
    fn recent_library_roots_report_verified_browse_totals() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let report = synthetic_scan_report(3, 100)?;
        store.apply_scan_report(&report)?;

        assert_eq!(
            store.recent_library_roots(1)?,
            vec![super::LibraryRootSummary {
                id: report.root_id,
                path: test_absolute_root("benchmark"),
                total: 3,
            }]
        );
        Ok(())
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
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [Uuid::from_u128(1)],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            None,
            "legacy whole-report scans must not publish an exact fingerprint generation"
        );
        Ok(())
    }

    #[test]
    fn initializes_full_schema_and_searches_assets() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();

        store.upsert_root(&RootRecord {
            id: root_id,
            path: test_absolute_root("library"),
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
    fn canvas_positions_are_atomic_root_scoped_upserted_and_returned_by_browse() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let root_id = Uuid::new_v4();
        let other_root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();
        let second_asset_id = Uuid::new_v4();
        for (id, name) in [(root_id, "canvas-primary"), (other_root_id, "canvas-other")] {
            store.upsert_root(&RootRecord {
                id,
                path: test_absolute_root(name),
                volume_id: None,
                created_at: 1,
            })?;
        }
        store.upsert_asset(&test_asset(asset_id))?;
        store.upsert_asset_location(&AssetLocationRecord {
            asset_id,
            root_id,
            relative_path: PathBuf::from("placed.jpg"),
            file_id: None,
            byte_size: 10,
            modified_at: 2,
            last_seen_at: 3,
        })?;
        let mut second_asset = test_asset(second_asset_id);
        second_asset.content_hash = Some("blake3:second-canvas-asset".to_owned());
        store.upsert_asset(&second_asset)?;
        store.upsert_asset_location(&AssetLocationRecord {
            asset_id: second_asset_id,
            root_id,
            relative_path: PathBuf::from("placed-second.jpg"),
            file_id: None,
            byte_size: 20,
            modified_at: 2,
            last_seen_at: 3,
        })?;
        let location_key = browse_location_key(&store, root_id, asset_id)?;
        let second_location_key = browse_location_key(&store, root_id, second_asset_id)?;
        let initial = CanvasRect::new(-120.5, 87.25, 320.0, 180.0)?;

        assert_eq!(
            store.set_canvas_position(root_id, location_key, initial, 10)?,
            initial
        );
        assert_eq!(
            store
                .list_browse_assets(root_id, 0, 10)?
                .assets
                .into_iter()
                .find(|asset| asset.location_key == location_key)
                .and_then(|asset| asset.canvas_rect),
            Some(initial)
        );
        let moved = CanvasRect::new(640.0, -48.0, 320.0, 180.0)?;
        assert_eq!(
            store.set_canvas_position(root_id, location_key, moved, 20)?,
            moved
        );
        assert_eq!(
            store.list_browse_locations(root_id, &[location_key])?.assets[0]
                .asset
                .canvas_rect,
            Some(moved)
        );
        let second_moved = CanvasRect::new(-320.0, 240.0, 160.0, 90.0)?;
        assert_eq!(
            store.set_canvas_positions(
                root_id,
                &[(location_key, moved), (second_location_key, second_moved)],
                25,
            )?,
            vec![(location_key, moved), (second_location_key, second_moved)]
        );
        let grouped = store.list_browse_locations(root_id, &[location_key, second_location_key])?;
        assert_eq!(
            grouped
                .assets
                .iter()
                .find(|entry| entry.asset.location_key == location_key)
                .and_then(|entry| entry.asset.canvas_rect),
            Some(moved)
        );
        assert_eq!(
            grouped
                .assets
                .iter()
                .find(|entry| entry.asset.location_key == second_location_key)
                .and_then(|entry| entry.asset.canvas_rect),
            Some(second_moved)
        );
        assert!(matches!(
            store.set_canvas_position(other_root_id, location_key, moved, 30),
            Err(CatalogError::AssetLocationNotFound)
        ));
        let uncommitted = CanvasRect::new(999.0, 999.0, 320.0, 180.0)?;
        assert!(matches!(
            store.set_canvas_positions(
                other_root_id,
                &[(location_key, uncommitted), (second_location_key, uncommitted)],
                31,
            ),
            Err(CatalogError::AssetLocationNotFound)
        ));
        assert_eq!(
            store.list_browse_locations(root_id, &[location_key])?.assets[0]
                .asset
                .canvas_rect,
            Some(moved),
            "a rejected group must not partially update any rectangle"
        );
        assert!(matches!(
            store.set_canvas_positions(root_id, &[], 32),
            Err(CatalogError::InvalidCanvasPositionBatch)
        ));
        assert!(matches!(
            store.set_canvas_positions(
                root_id,
                &[(location_key, moved), (location_key, uncommitted)],
                33,
            ),
            Err(CatalogError::DuplicateCanvasPosition(duplicate)) if duplicate == location_key
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM boards WHERE root_id = ?1",
                [root_id],
                |row| { row.get::<_, i64>(0) }
            )?,
            1
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM board_nodes", [], |row| row.get::<_, i64>(0))?,
            2
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        Ok(())
    }

    #[test]
    fn canvas_rect_rejects_non_finite_zero_and_unbounded_values() {
        for rect in [
            [f64::NAN, 0.0, 10.0, 10.0],
            [0.0, 0.0, 0.0, 10.0],
            [0.0, 0.0, 10.0, f64::INFINITY],
            [1_000_000_001.0, 0.0, 10.0, 10.0],
        ] {
            assert!(matches!(
                CanvasRect::new(rect[0], rect[1], rect[2], rect[3]),
                Err(CatalogError::InvalidCanvasRect)
            ));
        }
    }

    #[test]
    fn unicode_note_persists_after_reopen_and_is_indexed_atomically() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("catalog.sqlite3");
        let config = CatalogStoreConfig::local_default(database_path);
        let asset_id = Uuid::new_v4();
        let note = "Café d’été 日本語 🌅 — éclairage rasante";
        {
            let mut store = CatalogStore::open(&config)?;
            store.upsert_asset(&test_asset(asset_id))?;
            store.set_asset_note(asset_id, note)?;
            assert_eq!(store.asset_note(asset_id)?.as_deref(), Some(note));
            assert_eq!(store.search_asset_ids("Café", 10)?, [asset_id]);
            assert_eq!(store.search_asset_ids("日本語", 10)?, [asset_id]);
            store.quick_check()?;
        }

        let reopened = CatalogStore::open(&config)?;
        assert_eq!(reopened.asset_note(asset_id)?.as_deref(), Some(note));
        assert_eq!(reopened.search_asset_ids("été", 10)?, [asset_id]);
        Ok(())
    }

    #[test]
    fn asset_note_bounds_and_missing_assets_fail_closed() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let missing = Uuid::new_v4();
        assert!(matches!(
            store.set_asset_note(missing, "hello"),
            Err(CatalogError::AssetNotFound(id)) if id == missing
        ));
        let asset_id = Uuid::new_v4();
        store.upsert_asset(&test_asset(asset_id))?;
        let too_long = "é".repeat(MAX_ASSET_NOTE_CHARS.saturating_add(1));
        assert!(matches!(
            store.set_asset_note(asset_id, &too_long),
            Err(CatalogError::AssetNoteTooLong)
        ));
        assert_eq!(store.asset_note(asset_id)?, None);
        Ok(())
    }

    #[test]
    fn browse_search_is_root_scoped_paged_and_preserves_layout_indices() -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let primary_root = Uuid::new_v4();
        let other_root = Uuid::new_v4();
        for (id, root_name) in [(primary_root, "primary"), (other_root, "other")] {
            store.upsert_root(&RootRecord {
                id,
                path: test_absolute_root(root_name),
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
        assert_eq!(complete_page.context_total, 3);
        assert!(
            complete_page
                .assets
                .iter()
                .all(|result| result.layout_index < complete_page.context_total)
        );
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
        assert_eq!(empty.context_total, 3);
        assert!(empty.assets.is_empty());
        Ok(())
    }

    fn scoped_search_fixture() -> Result<(CatalogStore, Uuid, [Uuid; 3]), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let root_id = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root_id,
            path: test_absolute_root("scoped"),
            volume_id: None,
            created_at: 1,
        })?;
        let first = Uuid::new_v4();
        let favorite = Uuid::new_v4();
        let other_favorite = Uuid::new_v4();
        add_searchable_asset(&mut store, root_id, first, "00-a.jpg", "bretagne")?;
        add_searchable_asset(&mut store, root_id, favorite, "10-b.jpg", "bretagne")?;
        add_searchable_asset(&mut store, root_id, other_favorite, "trip/20-c.jpg", "alpes")?;
        store.update_asset_classification(first, 0, false, None, 9)?;
        store.update_asset_classification(favorite, 4, true, Some("red"), 10)?;
        store.update_asset_classification(other_favorite, 0, true, None, 11)?;
        Ok((store, root_id, [first, favorite, other_favorite]))
    }

    #[test]
    fn scoped_search_uses_the_navigable_order_without_a_root_wide_index() -> Result<(), CatalogError> {
        let (mut store, root_id, [_, favorite, other_favorite]) = scoped_search_fixture()?;

        let favorites = BrowseClassificationFilter {
            minimum_rating: None,
            favorite_only: true,
            label: None,
        };
        let favorite_page = store.search_scoped_browse_assets(
            root_id,
            "bretagne",
            0,
            40,
            SearchBrowseScope {
                collection_id: None,
                filter: &favorites,
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )?;
        let favorite_browse =
            store.list_sorted_browse_assets(root_id, &favorites, BrowseSort::default(), None, 0, 20)?;
        assert_eq!(favorite_page.total, 1);
        assert_eq!(favorite_page.context_total, favorite_browse.total);
        assert_eq!(favorite_page.context_total, 2);
        assert_eq!(favorite_page.assets.len(), 1);
        assert_eq!(favorite_page.assets[0].asset.asset_id, favorite);
        assert_eq!(favorite_page.assets[0].layout_index, 0);
        assert!(favorite_page.assets[0].layout_index < favorite_page.context_total);
        store.set_asset_note(favorite, "carnet de voyage")?;
        let noted_page = store.search_scoped_browse_assets(
            root_id,
            "carnet",
            0,
            40,
            SearchBrowseScope {
                collection_id: None,
                filter: &favorites,
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )?;
        assert_eq!(noted_page.total, 1);
        assert_eq!(noted_page.context_total, favorite_page.context_total);
        assert_eq!(noted_page.assets[0].asset.asset_id, favorite);
        assert_eq!(
            noted_page.assets[0].layout_index,
            favorite_page.assets[0].layout_index
        );

        let rated = BrowseClassificationFilter {
            minimum_rating: Some(4),
            favorite_only: false,
            label: None,
        };
        let rated_page = store.search_scoped_browse_assets(
            root_id,
            "bretagne",
            0,
            40,
            SearchBrowseScope {
                collection_id: None,
                filter: &rated,
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )?;
        assert_eq!(rated_page.total, 1);
        assert_eq!(rated_page.context_total, 1);
        assert_eq!(rated_page.assets[0].layout_index, 0);

        let folder_page = store.search_scoped_browse_assets(
            root_id,
            "alpes",
            0,
            40,
            SearchBrowseScope {
                collection_id: None,
                filter: &BrowseClassificationFilter::default(),
                sort: BrowseSort::default(),
                folder_prefix: Some("trip"),
            },
        )?;
        assert_eq!(folder_page.total, 1);
        assert_eq!(folder_page.context_total, 1);
        assert_eq!(folder_page.assets[0].layout_index, 0);
        assert_eq!(folder_page.assets[0].asset.asset_id, other_favorite);
        Ok(())
    }

    #[test]
    fn scoped_search_preserves_descending_and_manual_collection_order() -> Result<(), CatalogError> {
        let (mut store, root_id, [first, _, other_favorite]) = scoped_search_fixture()?;

        let descending = BrowseSort {
            field: BrowseSortField::Name,
            direction: BrowseSortDirection::Desc,
        };
        let descending_page = store.search_scoped_browse_assets(
            root_id,
            "bretagne",
            0,
            1,
            SearchBrowseScope {
                collection_id: None,
                filter: &BrowseClassificationFilter::default(),
                sort: descending,
                folder_prefix: None,
            },
        )?;
        let descending_browse = store.list_sorted_browse_assets(
            root_id,
            &BrowseClassificationFilter::default(),
            descending,
            None,
            0,
            20,
        )?;
        assert_eq!(descending_page.context_total, descending_browse.total);
        assert_eq!(descending_page.total, 2);
        assert_eq!(descending_page.assets.len(), 1);
        let first_hit = &descending_page.assets[0];
        let expected_index = descending_browse
            .assets
            .iter()
            .position(|asset| asset.asset_id == first_hit.asset.asset_id)
            .ok_or(CatalogError::AssetNotFound(first_hit.asset.asset_id))?;
        assert_eq!(first_hit.layout_index, expected_index);
        let second_page = store.search_scoped_browse_assets(
            root_id,
            "bretagne",
            1,
            1,
            SearchBrowseScope {
                collection_id: None,
                filter: &BrowseClassificationFilter::default(),
                sort: descending,
                folder_prefix: None,
            },
        )?;
        assert_eq!(second_page.assets.len(), 1);
        assert_ne!(second_page.assets[0].layout_index, first_hit.layout_index);

        let browse = store.list_browse_assets(root_id, 0, 20)?;
        let collection = store.create_manual_collection("Sélection", 20)?;
        let later = browse
            .assets
            .iter()
            .find(|asset| asset.asset_id == other_favorite)
            .ok_or(CatalogError::AssetNotFound(other_favorite))?;
        let earlier = browse
            .assets
            .iter()
            .find(|asset| asset.asset_id == first)
            .ok_or(CatalogError::AssetNotFound(first))?;
        store.add_locations_to_manual_collection(root_id, collection.id, &[later.location_key], 21)?;
        store.add_locations_to_manual_collection(root_id, collection.id, &[earlier.location_key], 22)?;
        let collection_page = store.search_scoped_browse_assets(
            root_id,
            "bretagne",
            0,
            40,
            SearchBrowseScope {
                collection_id: Some(collection.id),
                filter: &BrowseClassificationFilter::default(),
                sort: BrowseSort::default(),
                folder_prefix: None,
            },
        )?;
        let collection_browse = store.list_sorted_manual_collection_assets(
            root_id,
            collection.id,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            None,
            0,
            20,
        )?;
        assert_eq!(collection_page.total, 1);
        assert_eq!(collection_page.context_total, collection_browse.total);
        assert_eq!(collection_page.context_total, 2);
        assert_eq!(collection_page.assets[0].asset.asset_id, first);
        let collection_index = collection_browse
            .assets
            .iter()
            .position(|asset| asset.asset_id == first)
            .ok_or(CatalogError::AssetNotFound(first))?;
        assert_eq!(collection_page.assets[0].layout_index, collection_index);
        assert_eq!(collection_index, 1);
        Ok(())
    }

    #[test]
    fn browse_locations_refresh_is_bounded_root_scoped_and_preserves_layout_indices()
    -> Result<(), CatalogError> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let primary_root = Uuid::new_v4();
        let other_root = Uuid::new_v4();
        for (id, root_name) in [(primary_root, "primary"), (other_root, "other")] {
            store.upsert_root(&RootRecord {
                id,
                path: test_absolute_root(root_name),
                volume_id: None,
                created_at: 1,
            })?;
        }
        for (asset_id, relative_path) in [
            (Uuid::new_v4(), "00-first.jpg"),
            (Uuid::new_v4(), "10-middle.jpg"),
            (Uuid::new_v4(), "20-last.jpg"),
        ] {
            add_searchable_asset(&mut store, primary_root, asset_id, relative_path, "primary")?;
        }
        add_searchable_asset(&mut store, other_root, Uuid::new_v4(), "00-other.jpg", "other")?;

        let primary = store.list_browse_assets(primary_root, 0, 10)?;
        let other = store.list_browse_assets(other_root, 0, 10)?;
        let requested = [
            primary.assets[2].location_key,
            primary.assets[0].location_key,
            primary.assets[2].location_key,
            other.assets[0].location_key,
        ];
        let refreshed = store.list_browse_locations(primary_root, &requested)?;
        assert_eq!(refreshed.root_id, primary_root);
        assert_eq!(refreshed.total, 3);
        assert_eq!(
            refreshed
                .assets
                .iter()
                .map(|result| (result.layout_index, result.asset.location_key))
                .collect::<Vec<_>>(),
            vec![
                (0, primary.assets[0].location_key),
                (2, primary.assets[2].location_key)
            ]
        );
        let too_many = vec![Uuid::nil(); 10_001];
        assert!(matches!(
            store.list_browse_locations(primary_root, &too_many),
            Err(CatalogError::BrowseLocationLimitExceeded)
        ));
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
        let (verified, search_key): (i64, String) = store.connection.query_row(
            "SELECT path_key_verified, asset_id_search FROM asset_locations WHERE asset_id = ?1",
            [asset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(verified, 0, "a missing legacy file stays unverified");
        assert_eq!(search_key, asset_id.to_string());
        let absent = store.search_browse_assets(root_id, "archive", 0, 20)?;
        assert_eq!(absent.total, 0);
        assert_eq!(absent.context_total, 0);
        let key = NativePathKey::from_relative_path(Path::new("legacy.jpg"))?;
        store.connection.execute(
            "UPDATE asset_locations
             SET relative_path_key = ?1, path_key_verified = 1
             WHERE asset_id = ?2",
            params![key.as_blob(), asset_id],
        )?;
        let page = store.search_browse_assets(root_id, "archive", 0, 20)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.context_total, 1);
        assert_eq!(page.assets[0].asset.asset_id, asset_id);
        assert!(page.assets[0].layout_index < page.context_total);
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
        let (location_id_after, key_len_after, display_after, verified_after, exact_cleared): (
            Uuid,
            i64,
            String,
            i64,
            i64,
        ) = store.connection.query_row(
            "SELECT location_id, length(relative_path_key), relative_path_display, path_key_verified,
                        modified_at_seconds IS NULL AND modified_at_nanoseconds IS NULL
                 FROM asset_locations WHERE root_id = ?1 AND relative_path = 'observed.png'",
            [root_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )?;
        assert_eq!(location_id_after, observed_location_id);
        assert!(key_len_after > 0);
        assert_eq!(display_after, "observed.png");
        assert_eq!(verified_after, 1);
        assert_eq!(exact_cleared, 1);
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
                   'asset_locations_asset_id_idx',
                   'asset_locations_root_layout_idx', 'asset_locations_root_display_layout_idx',
                   'roots_native_path_key_unique',
                   'scan_observations_scan_file_id_key_idx'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            7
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
    fn upgrades_existing_v8_database_with_asset_owner_index_used_by_missing_lookup()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let root_path = temporary.path().join("library");
        std::fs::create_dir(&root_path)?;
        std::fs::write(root_path.join("observed.png"), b"fixture")?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let (_root_id, asset_id, _scan_id) = prepare_v7_snapshot_fixture(&database_path, &root_path)?;
        let mut connection = Connection::open(&database_path)?;
        configure_connection(&connection, false)?;
        apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            SNAPSHOT_STAGING_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'asset_locations_asset_id_idx'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        drop(connection);

        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
        assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
        let query_plan = {
            let mut statement = store
                .connection
                .prepare("EXPLAIN QUERY PLAN SELECT 1 FROM asset_locations WHERE asset_id = ?1 LIMIT 1")?;
            statement
                .query_map([asset_id], |row| row.get::<_, String>(3))?
                .collect::<Result<Vec<_>, _>>()?
        };
        assert!(
            query_plan
                .iter()
                .any(|detail| detail.contains("asset_locations_asset_id_idx")),
            "missing-state lookup did not use owner index: {query_plan:?}"
        );
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn upgrades_existing_v9_cache_entries_with_nullable_source_fingerprints()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let root_path = temporary.path().join("library");
        std::fs::create_dir(&root_path)?;
        std::fs::write(root_path.join("observed.png"), b"fixture")?;
        let database_path = temporary.path().join("catalog.sqlite3");
        prepare_v7_snapshot_fixture(&database_path, &root_path)?;
        let mut connection = Connection::open(&database_path)?;
        configure_connection(&connection, false)?;
        apply_snapshot_staging_migration(&mut connection, &mut |_| Ok(()))?;
        apply_migration(
            &mut connection,
            LOCATION_OWNER_INDEX_MIGRATION_VERSION,
            include_str!("../migrations/0009_asset_location_owner_index.sql"),
        )?;
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            LOCATION_OWNER_INDEX_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('cache_entries')
                 WHERE name IN (
                   'source_location_id', 'source_file_id_key', 'source_byte_size', 'source_modified_at'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        drop(connection);

        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
        assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('cache_entries')
                 WHERE name IN (
                   'source_location_id', 'source_file_id_key', 'source_byte_size', 'source_modified_at'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            4
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT source_location_id IS NULL
                   AND source_file_id_key IS NULL
                   AND source_byte_size IS NULL
                   AND source_modified_at IS NULL
                 FROM cache_entries WHERE cache_key = 'fixture-preview'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        drop(store);

        let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn upgrades_existing_v10_database_with_recoverable_rename_journal()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
        assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
        store.connection.execute_batch(
            "DROP TABLE rename_entries;
             DROP TABLE rename_operations;
             DELETE FROM schema_migrations WHERE version IN (11, 12);",
        )?;
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version IN (11, 12)",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        drop(store);

        let reopened = CatalogStore::open(&CatalogStoreConfig::local_default(database_path.clone()))?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            reopened.connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('rename_operations', 'rename_entries')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            2
        );
        assert_eq!(
            reopened.connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name IN (
                   'rename_operations_active_root_unique', 'rename_operations_state_updated_idx',
                   'rename_entries_state_idx', 'rename_entries_location_idx',
                   'rename_operations_parent_idx', 'rename_operations_live_undo_parent_unique'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            6
        );
        assert_eq!(
            reopened.connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'trigger' AND name IN (
                   'rename_operations_state_transition', 'rename_entries_state_transition',
                   'rename_operations_provenance_immutable',
                   'rename_operations_legacy_insert_forbidden'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            4
        );
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        drop(reopened);

        let reopened_again = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))?;
        assert_eq!(reopened_again.schema_version()?, CURRENT_SCHEMA_VERSION);
        reopened_again.quick_check()?;
        Ok(())
    }

    #[test]
    fn upgrades_v11_lineage_additively_and_preserves_legacy_rows() -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v11_catalog(&database_path)?;
        let operation_id = Uuid::new_v4();
        insert_v11_rename_operation(
            &connection,
            operation_id,
            Uuid::new_v4(),
            RenameOperationState::Cancelled,
        )?;
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            RENAME_JOURNAL_MIGRATION_VERSION
        );

        apply_migration(
            &mut connection,
            RENAME_LINEAGE_MIGRATION_VERSION,
            include_str!("../migrations/0012_rename_lineage.sql"),
        )?;

        assert_eq!(
            connection.query_row(
                "SELECT operation_kind, parent_operation_id IS NULL
                 FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )?,
            ("legacy".to_owned(), 1)
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('rename_operations')
                 WHERE name IN ('operation_kind', 'parent_operation_id')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            2
        );
        for assignment in [
            "operation_id = X'00000000000000000000000000000001'",
            "root_id = X'00000000000000000000000000000002'",
            "operation_kind = 'forward'",
            "parent_operation_id = X'00000000000000000000000000000003'",
            "plan_hash = zeroblob(32)",
            "analysis_hash = zeroblob(32)",
            "entry_count = 2",
            "created_at_ms = 9",
        ] {
            assert!(
                connection
                    .execute(
                        &format!("UPDATE rename_operations SET {assignment} WHERE operation_id = ?1"),
                        [operation_id],
                    )
                    .is_err(),
                "persisted rename provenance accepted mutation: {assignment}"
            );
        }
        assert!(
            insert_v11_rename_operation(
                &connection,
                Uuid::new_v4(),
                Uuid::new_v4(),
                RenameOperationState::Cancelled,
            )
            .is_err(),
            "new inserts must not inherit the Legacy migration default"
        );
        assert!(foreign_key_check_is_clean(&connection)?);
        let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        assert_eq!(quick_check, "ok");
        drop(connection);

        let config = CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        };
        let reopened = CatalogStore::open(&config)?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            reopened.connection.query_row(
                "SELECT operation_kind FROM rename_operations WHERE operation_id = ?1",
                [operation_id],
                |row| row.get::<_, String>(0),
            )?,
            "legacy"
        );
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        drop(reopened);
        let reopened_again = CatalogStore::open(&config)?;
        assert_eq!(reopened_again.schema_version()?, CURRENT_SCHEMA_VERSION);
        Ok(())
    }

    #[test]
    fn v12_lineage_migration_rolls_back_atomically_and_retries_on_reopen()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v11_catalog(&database_path)?;
        let faulty_migration = format!(
            "{}\nSELECT missing_column FROM rename_operations;",
            include_str!("../migrations/0012_rename_lineage.sql")
        );

        assert!(
            apply_migration(
                &mut connection,
                RENAME_LINEAGE_MIGRATION_VERSION,
                &faulty_migration,
            )
            .is_err()
        );
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            RENAME_JOURNAL_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('rename_operations')
                 WHERE name IN ('operation_kind', 'parent_operation_id')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE name IN (
                   'rename_operations_parent_idx', 'rename_operations_live_undo_parent_unique',
                   'rename_operations_provenance_immutable',
                   'rename_operations_legacy_insert_forbidden'
                 )",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        assert!(foreign_key_check_is_clean(&connection)?);
        let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        assert_eq!(quick_check, "ok");
        drop(connection);

        let config = CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        };
        let reopened = CatalogStore::open(&config)?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn upgrades_v12_scan_fingerprints_additively_and_rejects_partial_pairs()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v12_catalog(&database_path)?;
        let root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();
        let location_id = Uuid::new_v4();
        let scan_id = Uuid::new_v4();
        connection.execute(
            "INSERT INTO roots (id, path, created_at) VALUES (?1, '/legacy-v12', 1)",
            [root_id],
        )?;
        connection.execute(
            "INSERT INTO assets (id, media_type, width, height, created_at, updated_at)
             VALUES (?1, 'image/png', 8, 8, 1, 1)",
            [asset_id],
        )?;
        connection.execute(
            "INSERT INTO asset_locations (
               location_id, asset_id, root_id, relative_path, relative_path_display,
               byte_size, modified_at, last_seen_at
             ) VALUES (?1, ?2, ?3, 'legacy.png', 'legacy.png', 12, 1234, 2)",
            params![location_id, asset_id, root_id],
        )?;
        connection.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count
             ) VALUES (?1, 1, 2, 1, 0)",
            [root_id],
        )?;
        connection.execute(
            "INSERT INTO active_root_scans (
               root_id, scan_id, started_at, lease_expires_at, processed_count, total_count,
               discovered_count, issue_count
             ) VALUES (?1, ?2, 3, 9999999999999, 0, 1, 0, 0)",
            params![root_id, scan_id],
        )?;
        connection.execute(
            "INSERT INTO scan_observations (
               root_id, scan_id, relative_path_key, relative_path_display, byte_size, modified_at
             ) VALUES (?1, ?2, X'01', 'legacy.png', 12, 1234)",
            params![root_id, scan_id],
        )?;

        apply_migration(
            &mut connection,
            SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
            include_str!("../migrations/0013_scan_source_fingerprint.sql"),
        )?;
        assert_eq!(
            connection.query_row(
                "SELECT modified_at_seconds IS NULL, modified_at_nanoseconds IS NULL
                 FROM asset_locations WHERE location_id = ?1",
                [location_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?,
            (1, 1)
        );
        assert_eq!(
            connection.query_row(
                "SELECT modified_at_seconds IS NULL, modified_at_nanoseconds IS NULL
                 FROM scan_observations WHERE scan_id = ?1",
                [scan_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?,
            (1, 1)
        );
        assert_eq!(
            connection.query_row(
                "SELECT last_completed_scan_id IS NULL FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );

        for assignment in [
            "modified_at_seconds = 1, modified_at_nanoseconds = NULL",
            "modified_at_seconds = NULL, modified_at_nanoseconds = 1",
            "modified_at_seconds = 1, modified_at_nanoseconds = 1000000000",
        ] {
            assert!(
                connection
                    .execute(
                        &format!("UPDATE asset_locations SET {assignment} WHERE location_id = ?1"),
                        [location_id],
                    )
                    .is_err(),
                "asset location accepted invalid exact timestamp: {assignment}"
            );
            assert!(
                connection
                    .execute(
                        &format!("UPDATE scan_observations SET {assignment} WHERE scan_id = ?1"),
                        [scan_id],
                    )
                    .is_err(),
                "scan observation accepted invalid exact timestamp: {assignment}"
            );
        }
        connection.execute(
            "UPDATE asset_locations
             SET modified_at_seconds = 1, modified_at_nanoseconds = 234567890
             WHERE location_id = ?1",
            [location_id],
        )?;
        connection.execute(
            "UPDATE scan_observations
             SET modified_at_seconds = 1, modified_at_nanoseconds = 234567890
             WHERE scan_id = ?1",
            [scan_id],
        )?;
        assert!(
            connection
                .execute(
                    "UPDATE root_scan_state SET last_completed_scan_id = X'01' WHERE root_id = ?1",
                    [root_id],
                )
                .is_err()
        );
        assert!(foreign_key_check_is_clean(&connection)?);
        let quick_check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        assert_eq!(quick_check, "ok");
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn v13_scan_fingerprint_migration_rolls_back_atomically_and_retries_on_reopen()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v12_catalog(&database_path)?;
        let faulty_migration = format!(
            "{}\nSELECT missing_column FROM asset_locations;",
            include_str!("../migrations/0013_scan_source_fingerprint.sql")
        );
        assert!(
            apply_migration(
                &mut connection,
                SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION,
                &faulty_migration,
            )
            .is_err()
        );
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            RENAME_LINEAGE_MIGRATION_VERSION
        );
        for (table, columns) in [
            ("asset_locations", "modified_at_seconds','modified_at_nanoseconds"),
            (
                "scan_observations",
                "modified_at_seconds','modified_at_nanoseconds",
            ),
            ("root_scan_state", "last_completed_scan_id"),
        ] {
            let count = connection.query_row(
                &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name IN ('{columns}')"),
                [],
                |row| row.get::<_, i64>(0),
            )?;
            assert_eq!(count, 0, "partial v13 columns survived rollback in {table}");
        }
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn rename_journal_enforces_recovery_constraints_and_root_exclusivity()
    -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let root_id = Uuid::from_u128(0x11_0001);
        let first_operation_id = Uuid::from_u128(0x11_0002);
        insert_rename_operation(
            &store.connection,
            first_operation_id,
            root_id,
            RenameOperationState::Prepared,
        )?;
        insert_rename_entry(&store.connection, first_operation_id, RenameEntryState::Planned)?;

        let second_operation_id = Uuid::from_u128(0x11_0003);
        assert!(
            insert_rename_operation(
                &store.connection,
                second_operation_id,
                root_id,
                RenameOperationState::Prepared,
            )
            .is_err(),
            "a root with unresolved recovery state accepted a concurrent rename"
        );
        assert!(
            store
                .connection
                .execute(
                    "UPDATE rename_operations SET state = 'completed' WHERE operation_id = ?1",
                    [first_operation_id],
                )
                .is_err(),
            "the journal accepted a prepared-to-completed state jump"
        );
        assert!(
            store
                .connection
                .execute(
                    "UPDATE rename_entries SET state = 'completed'
                     WHERE operation_id = ?1 AND entry_index = 0",
                    [first_operation_id],
                )
                .is_err(),
            "the journal accepted a planned-to-completed entry jump"
        );
        store.connection.execute(
            "UPDATE rename_entries SET state = 'cancelled'
             WHERE operation_id = ?1 AND entry_index = 0",
            [first_operation_id],
        )?;
        store.connection.execute(
            "UPDATE rename_operations SET state = 'cancelled' WHERE operation_id = ?1",
            [first_operation_id],
        )?;
        insert_rename_operation(
            &store.connection,
            second_operation_id,
            root_id,
            RenameOperationState::Prepared,
        )?;

        assert!(
            store
                .connection
                .execute(
                    "INSERT INTO rename_entries (
                       operation_id, entry_index, publish_order, asset_id, location_id,
                       source_path_key, target_path_key, staging_path_key, source_file_id_key,
                       source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
                       transition_kind, state, updated_at_ms
                     ) VALUES (
                       ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04', 5, 6, 7,
                       'rename', 'planned', 10
                     )",
                    params![Uuid::from_u128(0x11_ffff), Uuid::new_v4(), Uuid::new_v4()],
                )
                .is_err(),
            "the journal accepted an orphan entry"
        );
        assert!(
            store
                .connection
                .execute(
                    "INSERT INTO rename_entries (
                       operation_id, entry_index, publish_order, asset_id, location_id,
                       source_path_key, target_path_key, staging_path_key, source_file_id_key,
                       source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
                       transition_kind, state, post_file_id_key, updated_at_ms
                     ) VALUES (
                       ?1, 0, 0, ?2, ?3, X'01', X'02', X'03', X'04', 5, 6, 7,
                       'rename', 'planned', X'05', 10
                     )",
                    params![second_operation_id, Uuid::new_v4(), Uuid::new_v4()],
                )
                .is_err(),
            "the journal accepted a partial post-operation fingerprint"
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn rename_lineage_loaders_reject_semantically_invalid_parent_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(false)?;
        let parent_operation_id = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            parent_operation_id,
            Uuid::new_v4(),
            RenameOperationState::Completed,
            RenameOperationLineage::Forward,
        )?;
        let incompatible_root_id = Uuid::new_v4();
        let child_operation_id = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            child_operation_id,
            incompatible_root_id,
            RenameOperationState::Prepared,
            RenameOperationLineage::Undo { parent_operation_id },
        )?;
        assert!(matches!(
            store.load_unresolved_rename_operations(),
            Err(CatalogError::MalformedRenameJournal)
        ));
        store.connection.execute(
            "DELETE FROM rename_operations WHERE operation_id = ?1",
            [child_operation_id],
        )?;

        let completed_child_id = Uuid::new_v4();
        insert_rename_operation_with_lineage(
            &store.connection,
            completed_child_id,
            incompatible_root_id,
            RenameOperationState::Completed,
            RenameOperationLineage::Undo { parent_operation_id },
        )?;
        insert_rename_entry(&store.connection, completed_child_id, RenameEntryState::Completed)?;
        assert!(matches!(
            store.completed_rename_operation(completed_child_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(matches!(
            store.terminal_rename_operation(completed_child_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(matches!(
            store.completed_rename_operation_evidence(completed_child_id),
            Err(CatalogError::MalformedRenameJournal)
        ));
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn sqlite_and_rust_rename_transition_graphs_are_identical() -> Result<(), Box<dyn std::error::Error>> {
        let store = CatalogStore::open_in_memory(false)?;
        let mut sequence = 0_u128;

        for from in RenameOperationState::ALL {
            for to in RenameOperationState::ALL {
                sequence += 1;
                let operation_id = Uuid::from_u128(0x12_0000 + sequence);
                let root_id = Uuid::from_u128(0x13_0000 + sequence);
                insert_rename_operation(&store.connection, operation_id, root_id, from)?;
                let accepted = store
                    .connection
                    .execute(
                        "UPDATE rename_operations SET state = ?2 WHERE operation_id = ?1",
                        params![operation_id, to.storage_code()],
                    )
                    .is_ok();
                assert_eq!(accepted, from.can_transition_to(to), "{from:?} -> {to:?}");
                store.connection.execute(
                    "DELETE FROM rename_operations WHERE operation_id = ?1",
                    [operation_id],
                )?;
            }
        }

        for from in RenameEntryState::ALL {
            for to in RenameEntryState::ALL {
                sequence += 1;
                let operation_id = Uuid::from_u128(0x14_0000 + sequence);
                let root_id = Uuid::from_u128(0x15_0000 + sequence);
                insert_rename_operation(
                    &store.connection,
                    operation_id,
                    root_id,
                    RenameOperationState::Prepared,
                )?;
                insert_rename_entry(&store.connection, operation_id, from)?;
                let accepted = store
                    .connection
                    .execute(
                        "UPDATE rename_entries SET state = ?2
                         WHERE operation_id = ?1 AND entry_index = 0",
                        params![operation_id, to.storage_code()],
                    )
                    .is_ok();
                assert_eq!(accepted, from.can_transition_to(to), "{from:?} -> {to:?}");
                store.connection.execute(
                    "DELETE FROM rename_operations WHERE operation_id = ?1",
                    [operation_id],
                )?;
            }
        }

        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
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

    #[cfg(unix)]
    #[test]
    fn lossily_identical_native_roots_keep_distinct_durable_ids() -> Result<(), Box<dyn std::error::Error>> {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        use atlas_library_scanner::{ScanOptions, ScanSession};

        let temporary = tempfile::tempdir()?;
        let first_path = temporary.path().join(OsString::from_vec(b"root-\x80".to_vec()));
        let second_path = temporary.path().join(OsString::from_vec(b"root-\x81".to_vec()));
        let template =
            ScanSession::start_with_id(temporary.path(), ScanOptions::default(), Uuid::from_u128(0x701))?;
        let mut first = template.progress();
        first.root_path_key = NativePathKey::from_absolute_path(&first_path)?;
        first.root_path_display = first.root_path_key.display_lossy();
        first.root_path = first.root_path_display.clone();
        first.root_file_id_key = None;
        let mut second = first.clone();
        second.scan_id = Uuid::from_u128(0x702);
        second.root_path_key = NativePathKey::from_absolute_path(&second_path)?;
        second.root_path_display = second.root_path_key.display_lossy();
        second.root_path = second.root_path_display.clone();
        assert_eq!(first.root_path_display, second.root_path_display);
        assert_eq!(first.root_id, second.root_id);

        let mut store = CatalogStore::open_in_memory(false)?;
        let first_claim = store.begin_scan_at(&first, 10, 100)?;
        let second_claim = store.begin_scan_at(&second, 10, 100)?;
        assert_ne!(first_claim.root_id, second_claim.root_id);
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM active_root_scans", [], |row| row
                    .get::<_, i64>(0))?,
            2
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(DISTINCT path) FROM roots", [], |row| row
                    .get::<_, i64>(0))?,
            2
        );

        assert!(store.cancel_scan(first_claim.root_id, first.scan_id)?);
        let mut rescan = first.clone();
        rescan.scan_id = Uuid::from_u128(0x703);
        let rescan_claim = store.begin_scan_at(&rescan, 20, 120)?;
        assert_eq!(rescan_claim.root_id, first_claim.root_id);
        assert!(store.cancel_scan(rescan_claim.root_id, rescan.scan_id)?);
        assert!(store.cancel_scan(second_claim.root_id, second.scan_id)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn durable_root_identity_distinguishes_move_from_replacement() -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};

        let temporary = tempfile::tempdir()?;
        let session =
            ScanSession::start_with_id(temporary.path(), ScanOptions::default(), Uuid::from_u128(0x711))?;
        let mut original = session.progress();
        let original_identity = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [1; 16],
        })?;
        original.root_file_id_key = Some(original_identity);
        let mut store = CatalogStore::open_in_memory(false)?;
        let original_claim = store.begin_scan_at(&original, 10, 100)?;
        assert!(store.cancel_scan(original_claim.root_id, original.scan_id)?);

        let moved_path = temporary.path().join("moved");
        let mut moved = original.clone();
        moved.scan_id = Uuid::from_u128(0x712);
        moved.root_path_key = NativePathKey::from_absolute_path(&moved_path)?;
        moved.root_path_display = moved.root_path_key.display_lossy();
        moved.root_path = moved.root_path_display.clone();
        let moved_claim = store.begin_scan_at(&moved, 20, 120)?;
        assert_eq!(moved_claim.root_id, original_claim.root_id);
        assert!(store.cancel_scan(moved_claim.root_id, moved.scan_id)?);

        let replacement_identity = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        })?;
        let mut replacement = moved.clone();
        replacement.scan_id = Uuid::from_u128(0x713);
        replacement.root_file_id_key = Some(replacement_identity);
        let replacement_claim = store.begin_scan_at(&replacement, 30, 130)?;
        assert_ne!(replacement_claim.root_id, original_claim.root_id);
        assert_eq!(
            store.connection.query_row(
                "SELECT path_key IS NULL AND path_key_verified = 0 FROM roots WHERE id = ?1",
                [original_claim.root_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert!(store.cancel_scan(replacement_claim.root_id, replacement.scan_id)?);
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
        let source_location_key: Uuid = store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [asset.asset_id],
            |row| row.get(0),
        )?;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "preview-key".to_owned(),
            asset_id: asset.asset_id,
            representation: "preview".to_owned(),
            lod: 320,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba"),
            byte_size: 320,
            source_location_key: Some(source_location_key),
            source_file_id_key: asset.file_id_key.clone(),
            source_byte_size: Some(asset.byte_size),
            source_modified_at_ms: Some(asset.modified_at_ms),
            last_accessed_at: 20,
            created_at: 10,
        })?;

        let page = store.list_browse_assets(report.root_id, 0, 100)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].file_name, "coast.png");
        let resolved = store.resolve_native_location(asset.asset_id, page.assets[0].location_key)?;
        assert_eq!(resolved.root_id, report.root_id);
        assert_eq!(resolved.path, image_path.canonicalize()?);
        assert_eq!(resolved.expected_byte_size, asset.byte_size);
        assert_eq!(resolved.expected_modified_at_ms, asset.modified_at_ms);
        assert_eq!(resolved.expected_file_id_key, asset.file_id_key);
        assert_eq!(resolved.width, Some(asset.width));
        assert_eq!(resolved.height, Some(asset.height));
        let mismatched_asset_id = Uuid::new_v4();
        let Err(mismatch) = store.resolve_native_location(mismatched_asset_id, page.assets[0].location_key)
        else {
            return Err("mismatched asset resolved a location capability".into());
        };
        assert!(matches!(&mismatch, CatalogError::AssetLocationNotFound));
        let public_error = mismatch.to_string();
        assert!(!public_error.contains(&mismatched_asset_id.to_string()));
        assert!(!public_error.contains(&page.assets[0].location_key.to_string()));
        assert!(!public_error.contains("coast.png"));
        let preview_path = Path::new("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba");
        assert_eq!(
            page.assets[0].preview_cache_path.as_deref(),
            Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-320.rgba")
        );
        assert!(store.update_asset_classification(asset.asset_id, 5, true, Some("yellow"), 40,)?);
        let classified = store.list_browse_assets(report.root_id, 0, 100)?;
        assert_eq!(classified.assets[0].rating, 5);
        assert!(classified.assets[0].favorite);
        assert_eq!(classified.assets[0].label.as_deref(), Some("yellow"));
        assert!(store.cache_entry_is_current(
            asset.asset_id,
            source_location_key,
            "preview",
            preview_path
        )?);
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
            source_location_key: Some(source_location_key),
            source_file_id_key: asset.file_id_key.clone(),
            source_byte_size: Some(asset.byte_size),
            source_modified_at_ms: Some(asset.modified_at_ms),
            last_accessed_at: 5,
            created_at: 4,
        })?;
        let cache_entries = store.list_cache_entries_lru("preview")?;
        assert_eq!(cache_entries.len(), 2);
        assert_eq!(cache_entries[0].cache_key, "older-preview-key");
        assert!(store.remove_cache_entry_by_key("older-preview-key")?);
        assert!(store.remove_cache_entry(asset.asset_id, "preview", preview_path)?);
        assert!(!store.cache_entry_is_current(
            asset.asset_id,
            source_location_key,
            "preview",
            preview_path
        )?);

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
    fn classification_filters_are_root_scoped_combined_and_paginated_after_filtering()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        for (name, channel) in [
            ("a-red-five.png", 1_u8),
            ("b-yellow-four.png", 2_u8),
            ("c-red-three.png", 3_u8),
            ("d-blue-two.png", 4_u8),
            ("e-unrated.png", 5_u8),
        ] {
            image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
                .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
        }
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;

        let page = store.list_browse_assets(report.root_id, 0, 10)?;
        assert_eq!(page.total, 5);
        for asset in &page.assets {
            let (rating, favorite, label) = match asset.file_name.as_str() {
                "a-red-five.png" => (5, true, Some("red")),
                "b-yellow-four.png" => (4, true, Some("yellow")),
                "c-red-three.png" => (3, false, Some("red")),
                "d-blue-two.png" => (2, true, Some("blue")),
                "e-unrated.png" => (0, false, None),
                unexpected => return Err(format!("unexpected browse fixture {unexpected}").into()),
            };
            assert!(store.update_asset_classification(asset.asset_id, rating, favorite, label, 100)?);
        }

        let minimum_three = BrowseClassificationFilter {
            minimum_rating: Some(3),
            favorite_only: false,
            label: None,
        };
        let minimum_page = store.list_filtered_browse_assets(report.root_id, &minimum_three, 1, 1)?;
        assert_eq!(minimum_page.total, 3);
        assert_eq!(minimum_page.offset, 1);
        assert_eq!(minimum_page.assets[0].file_name, "b-yellow-four.png");
        let layout = store.list_browse_layout(report.root_id, None, &minimum_three)?;
        assert_eq!(layout.len(), minimum_page.total);
        assert_eq!(layout[1].location_key, minimum_page.assets[0].location_key);
        for (index, item) in layout.iter().enumerate() {
            let paged = store.list_filtered_browse_assets(report.root_id, &minimum_three, index, 1)?;
            assert_eq!(item.location_key, paged.assets[0].location_key);
            assert_eq!(item.width, paged.assets[0].width);
            assert_eq!(item.height, paged.assets[0].height);
            assert!(item.display_aspect().is_finite() && item.display_aspect() > 0.0);
        }
        assert!(
            store
                .list_browse_layout(Uuid::new_v4(), None, &minimum_three)?
                .is_empty()
        );

        let combined = BrowseClassificationFilter {
            minimum_rating: Some(4),
            favorite_only: true,
            label: Some("yellow".to_owned()),
        };
        let combined_page = store.list_filtered_browse_assets(report.root_id, &combined, 0, 10)?;
        assert_eq!(combined_page.total, 1);
        assert_eq!(combined_page.assets[0].file_name, "b-yellow-four.png");
        let combined_layout = store.list_browse_layout(report.root_id, None, &combined)?;
        assert_eq!(combined_layout.len(), 1);
        assert_eq!(
            combined_layout[0].location_key,
            combined_page.assets[0].location_key
        );

        let favorites = store.list_filtered_browse_assets(
            report.root_id,
            &BrowseClassificationFilter {
                favorite_only: true,
                ..BrowseClassificationFilter::default()
            },
            0,
            10,
        )?;
        assert_eq!(favorites.total, 3);
        assert_eq!(
            favorites
                .assets
                .iter()
                .map(|asset| asset.file_name.as_str())
                .collect::<Vec<_>>(),
            ["a-red-five.png", "b-yellow-four.png", "d-blue-two.png"]
        );

        let red = store.list_filtered_browse_assets(
            report.root_id,
            &BrowseClassificationFilter {
                label: Some("red".to_owned()),
                ..BrowseClassificationFilter::default()
            },
            0,
            10,
        )?;
        assert_eq!(red.total, 2);
        assert_eq!(
            red.assets
                .iter()
                .map(|asset| asset.file_name.as_str())
                .collect::<Vec<_>>(),
            ["a-red-five.png", "c-red-three.png"]
        );

        for invalid in [0, 6] {
            assert!(matches!(
                store.list_filtered_browse_assets(
                    report.root_id,
                    &BrowseClassificationFilter {
                        minimum_rating: Some(invalid),
                        ..BrowseClassificationFilter::default()
                    },
                    0,
                    10,
                ),
                Err(CatalogError::InvalidMinimumBrowseRating(value)) if value == invalid
            ));
        }
        Ok(())
    }

    #[test]
    fn browse_sort_reorders_pages_and_layout_together() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        for (name, channel) in [("a.png", 11_u8), ("b.png", 22_u8), ("c.png", 33_u8)] {
            image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
                .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
        }
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        let names = |page: &BrowsePage| {
            page.assets
                .iter()
                .map(|asset| asset.file_name.clone())
                .collect::<Vec<_>>()
        };
        let default_page = store.list_browse_assets(report.root_id, 0, 10)?;
        assert_eq!(names(&default_page), ["a.png", "b.png", "c.png"]);
        let name_desc = store.list_sorted_browse_assets(
            report.root_id,
            &BrowseClassificationFilter::default(),
            BrowseSort {
                field: BrowseSortField::Name,
                direction: BrowseSortDirection::Desc,
            },
            None,
            0,
            10,
        )?;
        assert_eq!(names(&name_desc), ["c.png", "b.png", "a.png"]);
        let ratings = [5_u8, 1, 3];
        for (asset, rating) in default_page.assets.iter().zip(ratings) {
            assert!(store.update_asset_classification(asset.asset_id, rating, false, None, 100)?);
        }
        let rating_desc = store.list_sorted_browse_assets(
            report.root_id,
            &BrowseClassificationFilter::default(),
            BrowseSort {
                field: BrowseSortField::Rating,
                direction: BrowseSortDirection::Desc,
            },
            None,
            0,
            10,
        )?;
        assert_eq!(names(&rating_desc), ["a.png", "c.png", "b.png"]);
        let layout = store.list_sorted_browse_layout(
            report.root_id,
            None,
            &BrowseClassificationFilter::default(),
            BrowseSort {
                field: BrowseSortField::Rating,
                direction: BrowseSortDirection::Desc,
            },
            None,
        )?;
        assert_eq!(layout.len(), rating_desc.total);
        assert_eq!(layout[1].location_key, rating_desc.assets[1].location_key);
        Ok(())
    }

    #[test]
    fn browse_folder_prefix_scopes_pages_and_lists_parent_dirs() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        std::fs::create_dir_all(directory.path().join("travel/italy"))?;
        std::fs::create_dir_all(directory.path().join("home"))?;
        for (name, channel) in [
            ("root.png", 10_u8),
            ("travel/a.png", 20_u8),
            ("travel/b.png", 30_u8),
            ("travel/italy/c.png", 40_u8),
            ("home/desk.png", 50_u8),
        ] {
            image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
                .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
        }
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        let folders = store.list_browse_folders(report.root_id, None)?;
        assert_eq!(
            folders
                .iter()
                .map(|folder| (folder.prefix.as_str(), folder.asset_count))
                .collect::<Vec<_>>(),
            [("home", 1), ("travel", 3), ("travel/italy", 1)]
        );
        let travel = store.list_sorted_browse_assets(
            report.root_id,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            Some("travel"),
            0,
            10,
        )?;
        assert_eq!(
            travel
                .assets
                .iter()
                .map(|asset| asset.file_name.as_str())
                .collect::<Vec<_>>(),
            ["a.png", "b.png", "c.png"]
        );
        assert_eq!(travel.total, 3);
        let italy = store.list_sorted_browse_layout(
            report.root_id,
            None,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            Some("travel/italy"),
        )?;
        assert_eq!(italy.len(), 1);
        Ok(())
    }

    #[test]
    fn manual_collections_are_persistent_root_scoped_and_capability_fenced()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        for (name, channel) in [("a.png", 11_u8), ("b.png", 22_u8), ("c.png", 33_u8)] {
            image::ImageBuffer::from_pixel(4, 4, image::Rgba([channel, 0, 0, 255]))
                .save_with_format(directory.path().join(name), image::ImageFormat::Png)?;
        }
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let other_directory = tempfile::tempdir()?;
        image::ImageBuffer::from_pixel(4, 4, image::Rgba([44_u8, 0, 0, 255]))
            .save_with_format(other_directory.path().join("other.png"), image::ImageFormat::Png)?;
        let other_report = atlas_library_scanner::scan_root(
            other_directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;

        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        store.apply_scan_report(&other_report)?;
        assert!(matches!(
            store.create_manual_collection("  ", 1),
            Err(CatalogError::InvalidCollectionName)
        ));
        assert!(matches!(
            store.create_manual_collection("contrôle\ninterdit", 1),
            Err(CatalogError::InvalidCollectionName)
        ));
        assert!(matches!(
            store.create_manual_collection(&"x".repeat(super::MAX_COLLECTION_NAME_CHARS + 1), 1),
            Err(CatalogError::InvalidCollectionName)
        ));

        let collection = store.create_manual_collection("  Sélection client  ", 10)?;
        assert_eq!(collection.name, "Sélection client");
        let page = store.list_browse_assets(report.root_id, 0, 10)?;
        let selected = [page.assets[0].location_key, page.assets[1].location_key];
        assert_eq!(
            store.add_locations_to_manual_collection(report.root_id, collection.id, &selected, 20)?,
            2
        );
        assert_eq!(
            store.add_locations_to_manual_collection(report.root_id, collection.id, &selected, 21)?,
            0
        );
        assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 2);
        assert_eq!(
            store.list_manual_collections(other_report.root_id)?[0].asset_count,
            0
        );

        let collection_page = store.list_manual_collection_assets(
            report.root_id,
            collection.id,
            &BrowseClassificationFilter::default(),
            0,
            10,
        )?;
        assert_eq!(collection_page.total, 2);
        assert_eq!(collection_page.assets.len(), 2);
        let layout = store.list_browse_layout(
            report.root_id,
            Some(collection.id),
            &BrowseClassificationFilter::default(),
        )?;
        assert_eq!(
            layout.iter().map(|item| item.location_key).collect::<Vec<_>>(),
            collection_page
                .assets
                .iter()
                .map(|item| item.location_key)
                .collect::<Vec<_>>()
        );
        assert!(
            store
                .list_browse_layout(
                    other_report.root_id,
                    Some(collection.id),
                    &BrowseClassificationFilter::default()
                )?
                .is_empty()
        );

        assert!(store.update_asset_classification(page.assets[0].asset_id, 5, true, None, 30)?);
        let favorite_page = store.list_manual_collection_assets(
            report.root_id,
            collection.id,
            &BrowseClassificationFilter {
                favorite_only: true,
                ..BrowseClassificationFilter::default()
            },
            0,
            10,
        )?;
        assert_eq!(favorite_page.total, 1);
        assert!(favorite_page.assets[0].favorite);

        let invalid_request = [selected[0], Uuid::new_v4()];
        assert!(matches!(
            store.add_locations_to_manual_collection(report.root_id, collection.id, &invalid_request, 40),
            Err(CatalogError::AssetLocationNotFound)
        ));
        assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 2);

        assert_eq!(
            store.remove_locations_from_manual_collection(
                report.root_id,
                collection.id,
                &[selected[1]],
                50
            )?,
            1
        );
        assert_eq!(store.list_manual_collections(report.root_id)?[0].asset_count, 1);
        assert!(store.delete_manual_collection(collection.id)?);
        assert!(!store.delete_manual_collection(collection.id)?);
        assert!(store.list_manual_collections(report.root_id)?.is_empty());
        assert!(matches!(
            store.list_manual_collection_assets(
                report.root_id,
                collection.id,
                &BrowseClassificationFilter::default(),
                0,
                10,
            ),
            Err(CatalogError::ManualCollectionNotFound(id)) if id == collection.id
        ));
        Ok(())
    }

    #[test]
    fn native_location_resolution_rejects_unknown_and_deleted_keys_without_leaking_context()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let image_path = directory.path().join("private-source.png");
        image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, image::ImageFormat::Png)?;
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        let asset_id = report.assets[0].asset_id;
        let page = store.list_browse_assets(report.root_id, 0, 10)?;
        let location_key = page.assets[0].location_key;

        let unknown_location_key = Uuid::new_v4();
        let Err(unknown) = store.resolve_native_location(asset_id, unknown_location_key) else {
            return Err("unknown location capability resolved an asset".into());
        };
        assert!(matches!(&unknown, CatalogError::AssetLocationNotFound));
        assert!(!unknown.to_string().contains(&unknown_location_key.to_string()));

        store.connection.execute(
            "DELETE FROM asset_locations WHERE location_id = ?1",
            [location_key],
        )?;
        let Err(deleted) = store.resolve_native_location(asset_id, location_key) else {
            return Err("deleted location capability resolved an asset".into());
        };
        assert!(matches!(&deleted, CatalogError::AssetLocationNotFound));
        let public_error = deleted.to_string();
        assert!(!public_error.contains(&asset_id.to_string()));
        assert!(!public_error.contains(&location_key.to_string()));
        assert!(!public_error.contains("private-source.png"));
        Ok(())
    }

    #[test]
    fn source_fingerprint_invalidates_a_cache_entry_before_browse_exposes_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let image_path = directory.path().join("source.png");
        image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, image::ImageFormat::Png)?;
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        let asset = &report.assets[0];
        let page = store.list_browse_assets(report.root_id, 0, 10)?;
        let location_key = page.assets[0].location_key;
        let preview_path = PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba");
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "fingerprinted-preview".to_owned(),
            asset_id: asset.asset_id,
            representation: "preview".to_owned(),
            lod: 160,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: preview_path.clone(),
            byte_size: 64,
            source_location_key: Some(location_key),
            source_file_id_key: asset.file_id_key.clone(),
            source_byte_size: Some(asset.byte_size),
            source_modified_at_ms: Some(asset.modified_at_ms),
            last_accessed_at: 2,
            created_at: 1,
        })?;
        assert!(store.cache_entry_is_current(asset.asset_id, location_key, "preview", &preview_path)?);
        assert_eq!(
            store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
                .preview_cache_path
                .as_deref(),
            Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba")
        );

        store.connection.execute(
            "UPDATE asset_locations SET modified_at = modified_at + 1 WHERE location_id = ?1",
            [location_key],
        )?;
        assert!(!store.cache_entry_is_current(asset.asset_id, location_key, "preview", &preview_path)?);
        assert!(
            store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
                .preview_cache_path
                .is_none()
        );

        let resolved = store.resolve_native_location(asset.asset_id, location_key)?;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "fingerprinted-preview-retagged".to_owned(),
            asset_id: asset.asset_id,
            representation: "preview".to_owned(),
            lod: 160,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: preview_path,
            byte_size: 64,
            source_location_key: Some(resolved.location_key),
            source_file_id_key: resolved.expected_file_id_key,
            source_byte_size: Some(resolved.expected_byte_size),
            source_modified_at_ms: Some(resolved.expected_modified_at_ms),
            last_accessed_at: 3,
            created_at: 3,
        })?;
        assert_eq!(
            store.list_browse_assets(report.root_id, 0, 10)?.assets[0]
                .preview_cache_path
                .as_deref(),
            Some("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba")
        );
        Ok(())
    }

    #[test]
    fn prefers_a_current_640_preview_for_inspect_bins() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let image_path = directory.path().join("source.png");
        image::ImageBuffer::from_pixel(8, 6, image::Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, image::ImageFormat::Png)?;
        let report = atlas_library_scanner::scan_root(
            directory.path(),
            atlas_library_scanner::ScanOptions::default(),
        )?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&report)?;
        let asset = &report.assets[0];
        let asset_id = asset.asset_id;
        let file_id_key = asset.file_id_key.clone();
        let byte_size = asset.byte_size;
        let modified_at_ms = asset.modified_at_ms;
        let page = store.list_browse_assets(report.root_id, 0, 10)?;
        let location_key = page.assets[0].location_key;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "inspect-160".to_owned(),
            asset_id,
            representation: "preview".to_owned(),
            lod: 160,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba"),
            byte_size: 160,
            source_location_key: Some(location_key),
            source_file_id_key: file_id_key.clone(),
            source_byte_size: Some(byte_size),
            source_modified_at_ms: Some(modified_at_ms),
            last_accessed_at: 8,
            created_at: 1,
        })?;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "inspect-640".to_owned(),
            asset_id,
            representation: "preview".to_owned(),
            lod: 640,
            geometry_revision: 0,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-640.rgba"),
            byte_size: 640,
            source_location_key: Some(location_key),
            source_file_id_key: file_id_key,
            source_byte_size: Some(byte_size),
            source_modified_at_ms: Some(modified_at_ms),
            last_accessed_at: 4,
            created_at: 2,
        })?;
        assert_eq!(
            store.current_preview_relative_path(asset_id, location_key, 640)?,
            Some(PathBuf::from(
                "ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-640.rgba"
            ))
        );
        assert_eq!(
            store.current_preview_relative_path(asset_id, location_key, 160)?,
            Some(PathBuf::from(
                "ab/cd/hash/g0000/decoder-2/srgb/thumbnail/lod-160.rgba"
            ))
        );
        Ok(())
    }

    #[test]
    fn browse_search_and_preview_resolution_refuse_decoder_revision_one()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let root_id = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root_id,
            path: test_absolute_root("decoder"),
            volume_id: None,
            created_at: 1,
        })?;
        let asset_id = Uuid::new_v4();
        add_searchable_asset(&mut store, root_id, asset_id, "coast.jpg", "bretagne")?;
        let location_id: Uuid = store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [asset_id],
            |row| row.get(0),
        )?;
        let (file_id_blob, byte_size, modified_at): (Option<Vec<u8>>, i64, i64) =
            store.connection.query_row(
                "SELECT file_id_key, byte_size, modified_at FROM asset_locations WHERE location_id = ?1",
                [location_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
        let source_file_id_key = file_id_blob
            .as_deref()
            .map(atlas_native_file_id::NativeFileIdKey::try_from_blob)
            .transpose()?;
        let stale = PathBuf::from("ab/cd/deadbeef/g0002/decoder-1/srgb/thumbnail/lod-160.rgba");
        let current = PathBuf::from("ab/cd/deadbeef/g0002/decoder-2/srgb/thumbnail/lod-160.rgba");
        let source_byte_size = u64::try_from(byte_size)?;
        let entry = |cache_key: &str, relative_path: &Path, created_at: i64| CacheEntryRecord {
            cache_key: cache_key.to_owned(),
            asset_id,
            representation: "preview".to_owned(),
            lod: 160,
            geometry_revision: 2,
            color_space: "srgb".to_owned(),
            relative_path: relative_path.to_path_buf(),
            byte_size: 160,
            source_location_key: Some(location_id),
            source_file_id_key: source_file_id_key.clone(),
            source_byte_size: Some(source_byte_size),
            source_modified_at_ms: Some(modified_at),
            last_accessed_at: created_at,
            created_at,
        };
        store.upsert_cache_entry(&entry("stale-decoder", &stale, 1))?;
        assert!(
            store.list_browse_assets(root_id, 0, 10)?.assets[0]
                .preview_cache_path
                .is_none()
        );
        assert!(
            store
                .current_preview_relative_path(asset_id, location_id, 640)?
                .is_none()
        );
        assert!(
            store
                .cache_entry_path(asset_id, location_id, "preview", 160, 2)?
                .is_none()
        );
        assert!(
            store.search_browse_assets(root_id, "bretagne", 0, 10)?.assets[0]
                .asset
                .preview_cache_path
                .is_none()
        );
        assert!(store.cache_entry_is_current(asset_id, location_id, "preview", &stale)?);
        assert_eq!(
            store.list_cache_entries_lru("preview")?[0].cache_key,
            "stale-decoder"
        );

        store.upsert_cache_entry(&entry("current-decoder", &current, 2))?;
        let exposed = current.to_string_lossy().into_owned();
        assert_eq!(
            store.list_browse_assets(root_id, 0, 10)?.assets[0]
                .preview_cache_path
                .as_deref(),
            Some(exposed.as_str())
        );
        assert_eq!(
            store.current_preview_relative_path(asset_id, location_id, 160)?,
            Some(current.clone())
        );
        assert_eq!(
            store.cache_entry_path(asset_id, location_id, "preview", 160, 2)?,
            Some(current)
        );
        assert_eq!(
            store.search_browse_assets(root_id, "bretagne", 0, 10)?.assets[0]
                .asset
                .preview_cache_path
                .as_deref(),
            Some(exposed.as_str())
        );
        let retained = store
            .list_cache_entries_lru("preview")?
            .into_iter()
            .map(|record| record.cache_key)
            .collect::<Vec<_>>();
        assert_eq!(
            retained,
            vec!["stale-decoder".to_owned(), "current-decoder".to_owned()]
        );
        Ok(())
    }

    #[test]
    fn staged_batches_do_not_expose_locations_before_reconciliation() -> Result<(), Box<dyn std::error::Error>>
    {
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
        assert_eq!(visible_mid_scan.total, 3);
        assert!(
            visible_mid_scan
                .assets
                .iter()
                .all(|asset| asset.relative_path != "00-new.png")
        );
        while let Some(batch) = session.next_batch(1) {
            store.apply_scan_batch_at(&batch, 102, 1_002)?;
        }
        let completion = session.finish()?;
        let summary = store.complete_scan_at(&completion, 103)?;
        assert_eq!(summary.removed_location_count, 1);
        let reconciled = store.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(reconciled.total, 3);
        assert!(
            reconciled
                .assets
                .iter()
                .any(|asset| asset.relative_path == "00-new.png")
        );
        assert!(
            reconciled
                .assets
                .iter()
                .all(|asset| asset.relative_path != "image-0.png")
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
    #[allow(
        clippy::too_many_lines,
        reason = "the regression intentionally proves the complete batch lifecycle: staging, replay, conflict, cancellation, and takeover"
    )]
    fn scan_batches_stage_presence_idempotently_without_mutating_catalogue()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image = ImageBuffer::from_pixel(12, 8, Rgba([10_u8, 20, 30, 255]));
        image.save_with_format(directory.path().join("existing.png"), ImageFormat::Png)?;
        let initial = scan_root(directory.path(), ScanOptions::default())?;
        let root_id = initial.root_id;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.apply_scan_report(&initial)?;
        let before = (
            store.asset_count()?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                    row.get::<_, i64>(0)
                })?,
        );

        image.save_with_format(directory.path().join("decoded.png"), ImageFormat::Png)?;
        std::fs::write(directory.path().join("decode-red.png"), b"not a PNG")?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 10, 100)?;
        let batch = session.next_batch(256).ok_or("expected staged batch")?;
        assert_eq!(batch.observed_path_keys.len(), 3);
        assert_eq!(batch.assets.len(), 2);
        assert_eq!(store.apply_scan_batch_at(&batch, 20, 110)?, 3);
        let after_first_stage = (
            store.asset_count()?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            store
                .connection
                .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                    row.get::<_, i64>(0)
                })?,
        );
        assert_eq!(after_first_stage, before);
        let decode_red: (Option<String>, Option<i64>, Option<i64>) = store.connection.query_row(
            "SELECT media_type, width, height FROM scan_observations
             WHERE root_id = ?1 AND scan_id = ?2 AND relative_path_display = 'decode-red.png'",
            params![root_id, batch.progress.scan_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        assert_eq!(decode_red, (None, None, None));
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![root_id, batch.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            3
        );

        assert_eq!(store.apply_scan_batch_at(&batch, 21, 120)?, 3);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![root_id, batch.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            3
        );
        let mut conflicting = batch.clone();
        let decoded_index = conflicting
            .assets
            .iter()
            .position(|asset| asset.relative_path == "decoded.png")
            .ok_or("missing decoded observation")?;
        let decoded_key = conflicting.assets[decoded_index].relative_path_key.clone();
        conflicting.assets[decoded_index].byte_size =
            conflicting.assets[decoded_index].byte_size.saturating_add(1);
        let observed_index = conflicting
            .observed_path_keys
            .iter()
            .position(|observation| observation.relative_path_key == decoded_key)
            .ok_or("missing matching native observation")?;
        conflicting.observed_path_keys[observed_index].byte_size = conflicting.observed_path_keys
            [observed_index]
            .byte_size
            .saturating_add(1);
        assert!(matches!(
            store.apply_scan_batch_at(&conflicting, 22, 130),
            Err(CatalogError::ConflictingScanObservation { scan_id }) if scan_id == batch.progress.scan_id
        ));
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            3
        );
        assert_eq!(
            (
                store.asset_count()?,
                store
                    .connection
                    .query_row("SELECT COUNT(*) FROM asset_locations", [], |row| {
                        row.get::<_, i64>(0)
                    })?,
                store
                    .connection
                    .query_row("SELECT COUNT(*) FROM asset_search", [], |row| {
                        row.get::<_, i64>(0)
                    })?,
            ),
            before
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;

        assert!(store.cancel_scan(root_id, batch.progress.scan_id)?);
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            0
        );
        let mut retry = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&retry.progress(), 30, 100)?;
        let retry_batch = retry.next_batch(256).ok_or("expected retry batch")?;
        store.apply_scan_batch_at(&retry_batch, 40, 110)?;
        let takeover = ScanSession::start(directory.path(), ScanOptions::default())?;
        let claim = store.begin_scan_at(&takeover.progress(), 110, 210)?;
        assert_eq!(claim.recovered_scan_id, Some(retry_batch.progress.scan_id));
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            0
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn staging_constraint_and_conflict_failures_roll_back_progress_and_rows()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
        image.save_with_format(directory.path().join("first.png"), ImageFormat::Png)?;
        image.save_with_format(directory.path().join("second.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let mut invalid_session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&invalid_session.progress(), 10, 100)?;
        let mut invalid_batch = invalid_session.next_batch(256).ok_or("expected invalid batch")?;
        invalid_batch.assets[0].width = 0;
        assert!(matches!(
            store.apply_scan_batch_at(&invalid_batch, 20, 110),
            Err(CatalogError::Sqlite(error))
                if matches!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::ConstraintViolation)
                )
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT lease_expires_at, processed_count, discovered_count FROM active_root_scans
                 WHERE root_id = ?1",
                [invalid_batch.progress.root_id],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?
                )),
            )?,
            (100, 0, 0)
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            0
        );
        assert!(store.cancel_scan(invalid_batch.progress.root_id, invalid_batch.progress.scan_id)?);

        let mut conflict_session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&conflict_session.progress(), 30, 120)?;
        let conflict_batch = conflict_session
            .next_batch(256)
            .ok_or("expected conflict batch")?;
        let existing = conflict_batch
            .observed_path_keys
            .last()
            .ok_or("expected second observation")?;
        store.connection.execute(
            "INSERT INTO scan_observations (
               root_id, scan_id, relative_path_key, relative_path_display, file_id_key,
               byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds,
               media_type, width, height
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'image/png', 8, 8)",
            params![
                conflict_batch.progress.root_id,
                conflict_batch.progress.scan_id,
                existing.relative_path_key.as_blob(),
                existing.relative_path_display,
                existing
                    .file_id_key
                    .as_ref()
                    .map(atlas_native_file_id::NativeFileIdKey::as_blob),
                i64::try_from(existing.byte_size)?,
                existing.modified_at_ms,
                existing.modified_at_seconds,
                i64::from(if existing.modified_at_nanoseconds == 999_999_999 {
                    999_999_998
                } else {
                    existing.modified_at_nanoseconds + 1
                }),
            ],
        )?;
        assert!(matches!(
            store.apply_scan_batch_at(&conflict_batch, 40, 130),
            Err(CatalogError::ConflictingScanObservation { scan_id }) if scan_id == conflict_batch.progress.scan_id
        ));
        // The first pending row was only in the temp table, so a conflict on the second durable
        // row cannot partially persist it or the lease/progress refresh.
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM scan_observations", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT lease_expires_at, processed_count, discovered_count FROM active_root_scans
                 WHERE root_id = ?1",
                [conflict_batch.progress.root_id],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?
                )),
            )?,
            (120, 0, 0)
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn completion_reconciles_complete_and_empty_snapshots() -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession, scan_root};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
        image.save_with_format(directory.path().join("keep.png"), ImageFormat::Png)?;
        let initial = scan_root(directory.path(), ScanOptions::default())?;
        let root_id = initial.root_id;
        let mut store = CatalogStore::open_in_memory(false)?;
        store.apply_scan_report(&initial)?;
        std::fs::remove_file(directory.path().join("keep.png"))?;
        image.save_with_format(directory.path().join("unapplied.png"), ImageFormat::Png)?;
        let mut unapplied = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&unapplied.progress(), 10, 100)?;
        while let Some(batch) = unapplied.next_batch(256) {
            store.apply_scan_batch_at(&batch, 15, 105)?;
        }
        let completion = unapplied.finish()?;
        store.complete_scan_at(&completion, 20)?;
        assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 1);

        let empty_directory = tempfile::tempdir()?;
        let empty = ScanSession::start(empty_directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&empty.progress(), 30, 120)?;
        let empty_completion = empty.finish()?;
        store.complete_scan_at(&empty_completion, 40)?;
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn staged_completion_persists_exact_nanos_and_only_safe_owner_publishes_generation()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs::FileTimes;
        use std::time::{Duration, UNIX_EPOCH};

        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image_path = directory.path().join("exact.png");
        ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, ImageFormat::Png)?;
        let set_modified = |nanoseconds| -> Result<(), Box<dyn std::error::Error>> {
            let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
            file.set_times(
                FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, nanoseconds)),
            )?;
            Ok(())
        };
        set_modified(123_456_789)?;

        let mut store = CatalogStore::open_in_memory(false)?;
        let mut first = ScanSession::start(directory.path(), ScanOptions::default())?;
        let root_id = first.progress().root_id;
        store.begin_scan_at(&first.progress(), 10, 100)?;
        let first_batch = first.next_batch(256).ok_or("expected first exact batch")?;
        let first_observation = first_batch
            .observed_path_keys
            .first()
            .ok_or("expected first exact observation")?
            .clone();
        assert_ne!(first_observation.modified_at_nanoseconds % 1_000_000, 0);
        store.apply_scan_batch_at(&first_batch, 11, 101)?;
        let first_completion = first.finish()?;
        store.complete_scan_at(&first_completion, 12)?;
        assert_eq!(
            store.connection.query_row(
                "SELECT modified_at_seconds, modified_at_nanoseconds
                 FROM asset_locations WHERE root_id = ?1",
                [root_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
            )?,
            (
                first_observation.modified_at_seconds,
                first_observation.modified_at_nanoseconds
            )
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            Some(first_completion.progress.scan_id)
        );

        set_modified(987_654_321)?;
        let mut second = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&second.progress(), 20, 110)?;
        let second_batch = second.next_batch(256).ok_or("expected rescan batch")?;
        let second_observation = second_batch
            .observed_path_keys
            .first()
            .ok_or("expected rescan observation")?
            .clone();
        assert_ne!(
            first_observation.modified_at_nanoseconds,
            second_observation.modified_at_nanoseconds
        );
        store.apply_scan_batch_at(&second_batch, 21, 111)?;
        let second_completion = second.finish()?;
        store.complete_scan_at(&second_completion, 22)?;
        assert_eq!(
            store.connection.query_row(
                "SELECT modified_at_seconds, modified_at_nanoseconds
                 FROM asset_locations WHERE root_id = ?1",
                [root_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?)),
            )?,
            (
                second_observation.modified_at_seconds,
                second_observation.modified_at_nanoseconds
            )
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            Some(second_completion.progress.scan_id)
        );

        let mut stale = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&stale.progress(), 30, 120)?;
        let stale_batch = stale.next_batch(256).ok_or("expected stale batch")?;
        store.apply_scan_batch_at(&stale_batch, 31, 121)?;
        let stale_completion = stale.finish()?;
        let replacement = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&replacement.progress(), 121, 220)?;
        assert!(matches!(
            store.complete_scan_at(&stale_completion, 122),
            Err(CatalogError::ScanLeaseLost { scan_id, .. }) if scan_id == stale_completion.progress.scan_id
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            Some(second_completion.progress.scan_id)
        );
        assert!(store.cancel_scan(root_id, replacement.progress().scan_id)?);
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            Some(second_completion.progress.scan_id)
        );

        let mut unsafe_scan = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&unsafe_scan.progress(), 130, 230)?;
        let unsafe_batch = unsafe_scan.next_batch(256).ok_or("expected unsafe batch")?;
        store.apply_scan_batch_at(&unsafe_batch, 131, 231)?;
        let mut unsafe_completion = unsafe_scan.finish()?;
        unsafe_completion.reconciliation_safe = false;
        store.complete_scan_at(&unsafe_completion, 132)?;
        assert_eq!(
            store.connection.query_row(
                "SELECT last_completed_scan_id FROM root_scan_state WHERE root_id = ?1",
                [root_id],
                |row| row.get::<_, Option<Uuid>>(0),
            )?,
            None
        );
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn failed_completion_rolls_back_generation_and_exact_location_fingerprint()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs::FileTimes;
        use std::time::{Duration, UNIX_EPOCH};

        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image_path = directory.path().join("rollback.png");
        ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&image_path, ImageFormat::Png)?;
        let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
        file.set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_000, 111_222_333)),
        )?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let root_id = first.progress.root_id;
        let before: (i64, i64, Option<Uuid>) = store.connection.query_row(
            "SELECT locations.modified_at_seconds, locations.modified_at_nanoseconds,
                    state.last_completed_scan_id
             FROM asset_locations AS locations
             JOIN root_scan_state AS state ON state.root_id = locations.root_id
             WHERE locations.root_id = ?1",
            [root_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        assert_eq!(before.2, Some(first.progress.scan_id));

        let file = std::fs::OpenOptions::new().write(true).open(&image_path)?;
        file.set_times(
            FileTimes::new().set_modified(UNIX_EPOCH + Duration::new(1_700_000_001, 777_888_999)),
        )?;
        let mut failed = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&failed.progress(), 20, 120)?;
        let batch = failed.next_batch(256).ok_or("expected rollback batch")?;
        store.apply_scan_batch_at(&batch, 21, 121)?;
        let completion = failed.finish()?;
        store.connection.execute_batch(
            "CREATE TRIGGER fail_scan_completion
             BEFORE DELETE ON active_root_scans
             BEGIN
               SELECT RAISE(ABORT, 'injected scan completion failure');
             END;",
        )?;
        assert!(store.complete_scan_at(&completion, 22).is_err());
        let after: (i64, i64, Option<Uuid>) = store.connection.query_row(
            "SELECT locations.modified_at_seconds, locations.modified_at_nanoseconds,
                    state.last_completed_scan_id
             FROM asset_locations AS locations
             JOIN root_scan_state AS state ON state.root_id = locations.root_id
             WHERE locations.root_id = ?1",
            [root_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        assert_eq!(after, before);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
                params![root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn staged_batch_cursor_is_contiguous_and_replay_never_regresses_progress()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let image = ImageBuffer::from_pixel(8, 8, Rgba([1_u8, 2, 3, 255]));
        image.save_with_format(directory.path().join("first.png"), ImageFormat::Png)?;
        image.save_with_format(directory.path().join("second.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 10, 100)?;
        let first = session.next_batch(1).ok_or("expected first batch")?;
        assert_eq!(first.start_processed_count, 0);
        store.apply_scan_batch_at(&first, 20, 110)?;
        assert_eq!(store.apply_scan_batch_at(&first, 21, 120)?, 1);
        let second = session.next_batch(1).ok_or("expected second batch")?;
        assert_eq!(second.start_processed_count, 1);
        let mut gap = second.clone();
        gap.start_processed_count = 2;
        assert!(matches!(
            store.apply_scan_batch_at(&gap, 22, 130),
            Err(CatalogError::ScanBatchGap { scan_id }) if scan_id == second.progress.scan_id
        ));
        let mut changed_total = second.clone();
        changed_total.progress.total_count = changed_total.progress.total_count.saturating_add(1);
        assert!(matches!(
            store.apply_scan_batch_at(&changed_total, 22, 130),
            Err(CatalogError::ScanBatchProgressConflict { scan_id }) if scan_id == second.progress.scan_id
        ));
        assert_eq!(
            store.connection.query_row(
                "SELECT processed_count, total_count FROM active_root_scans WHERE root_id = ?1",
                [second.progress.root_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?,
            (1, 2)
        );
        store.apply_scan_batch_at(&second, 23, 130)?;
        assert_eq!(
            store.connection.query_row(
                "SELECT processed_count, total_count FROM active_root_scans WHERE root_id = ?1",
                [second.progress.root_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?,
            (2, 2)
        );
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
        let completion = second.finish()?;
        store.complete_scan_at(&completion, 152)?;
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
        store.complete_scan(&completion)?;
        assert!(!store.cancel_scan(completion.progress.root_id, completion.progress.scan_id)?);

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
        let completion = retry.finish()?;
        store.complete_scan_at(&completion, 140)?;
        assert!(!store.cancel_scan(root_id, completion.progress.scan_id)?);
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
    fn catalog_open_file_lock_is_exclusive() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("catalog.sqlite3");
        let held = acquire_catalog_open_lock(&database_path)?;
        let contended = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(catalog_open_lock_path(&database_path))?;
        assert!(FileExt::try_lock_exclusive(&contended).is_err());
        drop(held);
        FileExt::lock_exclusive(&contended)?;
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
    fn migrated_wal_catalog_opens_while_another_connection_is_writing()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::mpsc;

        let directory = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(directory.path().join("catalog.sqlite3"));
        let mut writer = CatalogStore::open(&config)?;
        let transaction = writer
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let opener_config = config;
        let (sender, receiver) = mpsc::channel();
        let (started_sender, started_receiver) = mpsc::channel();
        let opener = std::thread::spawn(move || {
            let _ = started_sender.send(());
            let result = CatalogStore::open(&opener_config).map(|_| ());
            let _ = sender.send(result);
        });

        started_receiver
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "catalog opener thread did not start")?;
        let opened_while_writing = receiver.recv_timeout(Duration::from_millis(500));
        drop(transaction);
        opener.join().map_err(|_| "catalog opener panicked")?;
        let opened_while_writing =
            opened_while_writing.map_err(|_| "a migrated WAL catalog blocked behind an unrelated writer")?;
        opened_while_writing?;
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

    #[test]
    fn completion_preserves_search_metadata_after_the_last_location_disappears()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let nested = directory.path().join("nested");
        std::fs::create_dir(&nested)?;
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(nested.join("tagged.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
        store.replace_search_document(&SearchDocument {
            asset_id,
            file_name: "tagged.png".to_owned(),
            path: "nested/tagged.png".to_owned(),
            tags: "irreplaceable-tag".to_owned(),
            metadata: "user-note".to_owned(),
        })?;

        std::fs::remove_file(nested.join("tagged.png"))?;
        let removed = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
        assert_eq!(removed.progress.total_count, 0);
        assert_eq!(store.search_asset_ids("irreplaceable", 10)?, [asset_id]);
        assert_eq!(
            store.connection.query_row(
                "SELECT file_name, path, tags, metadata FROM asset_search WHERE asset_id = ?1",
                [asset_id.to_string()],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?
                )),
            )?,
            (
                "tagged.png".to_owned(),
                "nested/tagged.png".to_owned(),
                "irreplaceable-tag".to_owned(),
                "user-note".to_owned(),
            )
        );
        assert_eq!(
            store
                .connection
                .query_row("SELECT missing FROM assets WHERE id = ?1", [asset_id], |row| row
                    .get::<_, i64>(
                    0
                ))?,
            1
        );
        Ok(())
    }

    #[test]
    fn unchanged_completion_avoids_timestamp_only_catalogue_writes() -> Result<(), Box<dyn std::error::Error>>
    {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(directory.path().join("warm.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
        let before: (i64, i64) = store.connection.query_row(
            "SELECT a.updated_at, l.last_seen_at
             FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id WHERE a.id = ?1",
            [asset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        reconcile_directory_snapshot(&mut store, directory.path(), 1_000)?;
        let after: (i64, i64) = store.connection.query_row(
            "SELECT a.updated_at, l.last_seen_at
             FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id WHERE a.id = ?1",
            [asset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(after, before);
        Ok(())
    }

    #[test]
    fn native_rename_preserves_asset_location_edits_cache_and_search_tags()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let old_path = directory.path().join("old.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(&old_path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
        let location_id: Uuid = store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [asset_id],
            |row| row.get(0),
        )?;
        let (source_file_id_blob, source_byte_size, source_modified_at_ms): (Option<Vec<u8>>, i64, i64) =
            store.connection.query_row(
                "SELECT file_id_key, byte_size, modified_at FROM asset_locations WHERE location_id = ?1",
                [location_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
        let source_file_id_key = source_file_id_blob
            .as_deref()
            .map(atlas_native_file_id::NativeFileIdKey::try_from_blob)
            .transpose()?;
        store.update_asset_classification(asset_id, 5, true, Some("yellow"), 20)?;
        store.rotate_asset(asset_id, true, 21)?;
        store.upsert_cache_entry(&CacheEntryRecord {
            cache_key: "rename-preview".to_owned(),
            asset_id,
            representation: "preview".to_owned(),
            lod: 320,
            geometry_revision: 1,
            color_space: "srgb".to_owned(),
            relative_path: PathBuf::from("previews/rename.rgba"),
            byte_size: 64,
            source_location_key: Some(location_id),
            source_file_id_key,
            source_byte_size: Some(u64::try_from(source_byte_size)?),
            source_modified_at_ms: Some(source_modified_at_ms),
            last_accessed_at: 21,
            created_at: 21,
        })?;
        store.replace_search_document(&SearchDocument {
            asset_id,
            file_name: "old.png".to_owned(),
            path: "old.png".to_owned(),
            tags: "keep-this-tag".to_owned(),
            metadata: "keep-this-note".to_owned(),
        })?;

        std::fs::rename(&old_path, directory.path().join("folder-new.png"))?;
        reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
        let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
        assert_eq!(page.total, 1);
        assert_eq!(page.assets[0].asset_id, asset_id);
        assert_eq!(page.assets[0].relative_path, "folder-new.png");
        assert_eq!(page.assets[0].rating, 5);
        assert!(page.assets[0].favorite);
        assert_eq!(page.assets[0].quarter_turns, 1);
        assert_eq!(
            store.connection.query_row(
                "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
                [asset_id],
                |row| row.get::<_, Uuid>(0),
            )?,
            location_id
        );
        assert!(store.cache_entry_is_current(
            asset_id,
            location_id,
            "preview",
            Path::new("previews/rename.rgba")
        )?);
        assert_eq!(store.search_asset_ids("keep", 10)?, [asset_id]);
        assert_eq!(
            store.connection.query_row(
                "SELECT file_name, path FROM asset_search WHERE asset_id = ?1",
                [asset_id.to_string()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?,
            ("folder-new.png".to_owned(), "folder-new.png".to_owned())
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unsafe_completion_never_consumes_an_unobserved_location_as_a_rename()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};
        use std::collections::HashSet;

        let directory = tempfile::tempdir()?;
        let original = directory.path().join("original.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(&original, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;

        std::fs::rename(&original, directory.path().join("renamed.png"))?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 30, 130)?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, 31, 131)?;
        }
        let mut completion = session.finish()?;
        completion.reconciliation_safe = false;
        store.complete_scan_at(&completion, 32)?;

        let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
        assert_eq!(page.total, 2);
        assert!(page.assets.iter().all(|asset| asset.asset_id == asset_id));
        let paths = page
            .assets
            .iter()
            .map(|asset| asset.relative_path.as_str())
            .collect::<HashSet<_>>();
        assert_eq!(paths, HashSet::from(["original.png", "renamed.png"]));
        Ok(())
    }

    #[test]
    fn replacement_at_the_same_path_allocates_new_asset_and_location_identities()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let archive = tempfile::tempdir()?;
        let path = directory.path().join("replace.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let old_asset_id = store.list_browse_assets(first.progress.root_id, 0, 10)?.assets[0].asset_id;
        let old_location_id: Uuid = store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [old_asset_id],
            |row| row.get(0),
        )?;
        store.update_asset_classification(old_asset_id, 5, true, Some("yellow"), 20)?;

        std::fs::rename(&path, archive.path().join("old-replace.png"))?;
        ImageBuffer::from_pixel(13, 11, Rgba([8_u8, 6, 4, 255])).save_with_format(&path, ImageFormat::Png)?;
        reconcile_directory_snapshot(&mut store, directory.path(), 30)?;

        let page = store.list_browse_assets(first.progress.root_id, 0, 10)?;
        assert_eq!(page.total, 1);
        let new_asset_id = page.assets[0].asset_id;
        assert_ne!(new_asset_id, old_asset_id);
        assert_eq!(
            (page.assets[0].width, page.assets[0].height),
            (Some(13), Some(11))
        );
        let new_location_id: Uuid = store.connection.query_row(
            "SELECT location_id FROM asset_locations WHERE asset_id = ?1",
            [new_asset_id],
            |row| row.get(0),
        )?;
        assert_ne!(new_location_id, old_location_id);
        assert_eq!(
            store.connection.query_row(
                "SELECT missing, rating, favorite FROM assets WHERE id = ?1",
                [old_asset_id],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?
                )),
            )?,
            (1, 5, 1)
        );
        Ok(())
    }

    #[test]
    fn disappeared_file_keeps_classification_and_returns_with_the_same_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let archive = tempfile::tempdir()?;
        let path = directory.path().join("keep.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let root_id = first.progress.root_id;
        let page = store.list_browse_assets(root_id, 0, 10)?;
        let asset_id = page.assets[0].asset_id;
        let location_id = page.assets[0].location_key;
        store.update_asset_classification(asset_id, 5, true, Some("red"), 20)?;
        let edit = GeometryEdit::default().rotate_clockwise();
        store.save_geometry_edit(asset_id, &edit, 21)?;

        std::fs::rename(&path, archive.path().join("keep.png"))?;
        reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
        assert_eq!(store.list_browse_assets(root_id, 0, 10)?.total, 0);
        assert_eq!(
            store.connection.query_row(
                "SELECT missing, rating, favorite, label FROM assets WHERE id = ?1",
                [asset_id],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<String>>(3)?
                )),
            )?,
            (1, 5, 1, Some("red".to_owned()))
        );
        assert_eq!(store.geometry_edit(asset_id)?, Some(edit.clone()));

        std::fs::rename(archive.path().join("keep.png"), &path)?;
        reconcile_directory_snapshot(&mut store, directory.path(), 50)?;
        let returned = store.list_browse_assets(root_id, 0, 10)?;
        assert_eq!(returned.total, 1);
        assert_eq!(returned.assets[0].asset_id, asset_id);
        assert_eq!(returned.assets[0].location_key, location_id);
        assert_eq!(returned.assets[0].rating, 5);
        assert!(returned.assets[0].favorite);
        assert_eq!(returned.assets[0].label.as_deref(), Some("red"));
        assert!(!returned.assets[0].missing);
        assert_eq!(returned.assets[0].quarter_turns, 1);
        assert_eq!(store.geometry_edit(asset_id)?, Some(edit));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_two_file_swap_preserves_the_identities_attached_to_each_file()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let first_path = directory.path().join("first.png");
        let second_path = directory.path().join("second.png");
        ImageBuffer::from_pixel(9, 7, Rgba([1_u8, 2, 3, 255]))
            .save_with_format(&first_path, ImageFormat::Png)?;
        ImageBuffer::from_pixel(13, 11, Rgba([4_u8, 5, 6, 255]))
            .save_with_format(&second_path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let identities = {
            let mut statement = store.connection.prepare(
                "SELECT relative_path_display, asset_id, location_id
                 FROM asset_locations WHERE root_id = ?1",
            )?;
            statement
                .query_map([initial.progress.root_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        (row.get::<_, Uuid>(1)?, row.get::<_, Uuid>(2)?),
                    ))
                })?
                .collect::<Result<HashMap<_, _>, _>>()?
        };
        let first_identity = identities
            .get("first.png")
            .copied()
            .ok_or("missing first identity")?;
        let second_identity = identities
            .get("second.png")
            .copied()
            .ok_or("missing second identity")?;

        let temporary_path = directory.path().join("swap.tmp");
        std::fs::rename(&first_path, &temporary_path)?;
        std::fs::rename(&second_path, &first_path)?;
        std::fs::rename(&temporary_path, &second_path)?;
        reconcile_directory_snapshot(&mut store, directory.path(), 30)?;

        let swapped = {
            let mut statement = store.connection.prepare(
                "SELECT relative_path_display, asset_id, location_id
                 FROM asset_locations WHERE root_id = ?1",
            )?;
            statement
                .query_map([initial.progress.root_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        (row.get::<_, Uuid>(1)?, row.get::<_, Uuid>(2)?),
                    ))
                })?
                .collect::<Result<HashMap<_, _>, _>>()?
        };
        assert_eq!(swapped.get("first.png"), Some(&second_identity));
        assert_eq!(swapped.get("second.png"), Some(&first_identity));
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn decode_failure_preserves_existing_media_and_creates_a_presence_placeholder()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let existing_path = directory.path().join("existing.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(&existing_path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let existing_asset_id = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].asset_id;

        std::fs::write(&existing_path, b"corrupt but still present")?;
        std::fs::write(directory.path().join("new-corrupt.png"), b"also not decodable")?;
        let completion = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
        assert_eq!(completion.progress.discovered_count, 0);
        assert_eq!(completion.progress.issue_count, 2);

        let existing: (String, Option<i64>, Option<i64>, i64) = store.connection.query_row(
            "SELECT media_type, width, height, missing FROM assets WHERE id = ?1",
            [existing_asset_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        assert_eq!(existing, ("image/png".to_owned(), Some(9), Some(7), 0));
        let placeholder: (String, Option<i64>, Option<i64>, i64) = store.connection.query_row(
            "SELECT a.media_type, a.width, a.height, a.missing
             FROM assets AS a JOIN asset_locations AS l ON l.asset_id = a.id
             WHERE l.root_id = ?1 AND l.relative_path_display = 'new-corrupt.png'",
            [initial.progress.root_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        assert_eq!(
            placeholder,
            ("application/octet-stream".to_owned(), None, None, 0)
        );
        assert_eq!(
            store.list_browse_assets(initial.progress.root_id, 0, 10)?.total,
            2
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn reconciliation_fault_after_key_release_rolls_back_catalogue_and_retains_staging()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let old_path = directory.path().join("before.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(&old_path, ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].clone();

        std::fs::rename(&old_path, directory.path().join("after.png"))?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 30, 130)?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, 31, 131)?;
        }
        let completion = session.finish()?;
        store.connection.execute_batch(
            "CREATE TEMP TRIGGER fail_reconciliation_after_release
             BEFORE UPDATE OF relative_path_display ON asset_locations
             WHEN NEW.relative_path_display = 'after.png'
             BEGIN SELECT RAISE(ABORT, 'injected reconciliation fault'); END;",
        )?;
        assert!(matches!(
            store.complete_scan_at(&completion, 32),
            Err(CatalogError::Sqlite(_))
        ));
        store
            .connection
            .execute_batch("DROP TRIGGER fail_reconciliation_after_release")?;

        let after = store.list_browse_assets(initial.progress.root_id, 0, 10)?;
        assert_eq!(after.assets, [before]);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn malformed_staged_native_key_fails_closed_and_retains_the_scan_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255]))
            .save_with_format(directory.path().join("stable.png"), ImageFormat::Png)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?;

        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 30, 130)?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, 31, 131)?;
        }
        let completion = session.finish()?;
        store.connection.execute(
            "UPDATE scan_observations SET relative_path_key = X'01'
             WHERE root_id = ?1 AND scan_id = ?2",
            params![completion.progress.root_id, completion.progress.scan_id],
        )?;
        assert!(matches!(
            store.complete_scan_at(&completion, 32),
            Err(CatalogError::NativePath(_))
        ));
        assert_eq!(store.list_browse_assets(initial.progress.root_id, 0, 10)?, before);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn ambiguous_file_identity_rolls_back_completion_and_retains_staging()
    -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first.png");
        ImageBuffer::from_pixel(9, 7, Rgba([2_u8, 4, 6, 255])).save_with_format(&first, ImageFormat::Png)?;
        std::fs::hard_link(&first, directory.path().join("second.png"))?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let initial = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let original_asset = store.list_browse_assets(initial.progress.root_id, 0, 10)?.assets[0].asset_id;
        let split_asset = Uuid::new_v4();
        let mut split_record = test_asset(split_asset);
        split_record.content_hash = None;
        store.upsert_asset(&split_record)?;
        store.connection.execute(
            "UPDATE asset_locations SET asset_id = ?1, asset_id_search = ?2
             WHERE root_id = ?3 AND relative_path_display = 'second.png'",
            params![split_asset, split_asset.to_string(), initial.progress.root_id],
        )?;
        let before = store.list_browse_assets(initial.progress.root_id, 0, 10)?;

        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at(&session.progress(), 30, 130)?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, 31, 131)?;
        }
        let completion = session.finish()?;
        assert!(matches!(
            store.complete_scan_at(&completion, 32),
            Err(CatalogError::Reconciliation(
                ReconciliationError::AmbiguousReconciliation { .. }
            ))
        ));
        assert_eq!(store.list_browse_assets(initial.progress.root_id, 0, 10)?, before);
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM active_root_scans WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            store.connection.query_row(
                "SELECT COUNT(*) FROM scan_observations WHERE root_id = ?1 AND scan_id = ?2",
                params![completion.progress.root_id, completion.progress.scan_id],
                |row| row.get::<_, i64>(0),
            )?,
            2
        );
        assert!(
            store.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1)",
                [original_asset],
                |row| row.get::<_, i64>(0),
            )? != 0
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn completion_groups_new_hardlinks_under_one_asset() -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first.png");
        ImageBuffer::from_pixel(7, 5, Rgba([2_u8, 4, 6, 255])).save_with_format(&first, ImageFormat::Png)?;
        std::fs::hard_link(&first, directory.path().join("second.png"))?;

        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        let mut store = CatalogStore::open_in_memory(true)?;
        store.begin_scan_at(&session.progress(), 10, 100)?;
        while let Some(batch) = session.next_batch(16) {
            store.apply_scan_batch_at(&batch, 20, 110)?;
        }
        let completion = session.finish()?;
        store.complete_scan_at(&completion, 30)?;

        let page = store.list_browse_assets(completion.progress.root_id, 0, 10)?;
        assert_eq!(page.total, 2);
        assert_eq!(page.assets[0].asset_id, page.assets[1].asset_id);
        let (assets, locations): (i64, i64) = store.connection.query_row(
            "SELECT (SELECT COUNT(*) FROM assets), (SELECT COUNT(*) FROM asset_locations)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!((assets, locations), (1, 2));
        assert!(foreign_key_check_is_clean(&store.connection)?);
        store.quick_check()?;
        Ok(())
    }

    fn file_type_descriptor(
        model: &str,
    ) -> Result<DetectorDescriptor, atlas_file_type_core::FileTypeContractError> {
        DetectorDescriptor::new("magika", "1.1.0", model, "high-confidence")
    }

    async fn detect_file_type_candidate(
        candidate: &super::FileTypeDetectionCandidate,
        descriptor: &DetectorDescriptor,
    ) -> Result<Box<super::DetectedFileType>, Box<dyn std::error::Error>> {
        let request_id = Uuid::new_v4();
        let request = FileTypeDetectionRequest::new(
            request_id,
            candidate.location_id(),
            candidate.absolute_path().clone(),
            candidate.fingerprint().clone(),
            candidate.claimed_extension().map(ToOwned::to_owned),
        )?;
        let response = FileTypeCandidate::new(
            "png",
            "image/png",
            "image",
            ConfidenceScore::from_parts(990_000)?,
            DetectionDecision::Trusted,
            ["png"],
        )?;
        let detector = FakeFileTypeDetector::scripted(
            descriptor.clone(),
            [(request_id, FakeDetectionResponse::detected(response))],
        );
        let runner =
            FileTypeDetectionRunner::new(FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)?);
        match runner
            .detect(&detector, &request, &DetectionCancellation::default())
            .await
        {
            FileTypeDetectionOutcome::Detected(result) => Ok(result),
            FileTypeDetectionOutcome::NotDetected(failure) => {
                Err(format!("unexpected redacted detection failure: {failure:?}").into())
            }
        }
    }

    #[test]
    fn v14_file_type_cache_migration_is_additive_atomic_and_reopenable()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v13_catalog(&database_path)?;
        let faulty_migration = format!(
            "{}\nSELECT missing_column FROM file_type_detections;",
            include_str!("../migrations/0014_file_type_detection_cache.sql")
        );
        assert!(
            apply_migration(
                &mut connection,
                FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION,
                &faulty_migration,
            )
            .is_err()
        );
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            SCAN_SOURCE_FINGERPRINT_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'file_type_detections'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            reopened
                .connection
                .query_row("SELECT COUNT(*) FROM file_type_detections", [], |row| row
                    .get::<_, i64>(0),)?,
            0
        );
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn v15_canvas_board_migration_is_additive_atomic_and_reopenable() -> Result<(), Box<dyn std::error::Error>>
    {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v14_catalog(&database_path)?;
        let legacy_board_id = Uuid::new_v4();
        connection.execute(
            "INSERT INTO boards (id, name, created_at, updated_at) VALUES (?1, 'Legacy', 1, 1)",
            [legacy_board_id],
        )?;
        let faulty_migration = format!(
            "{}\nSELECT missing_column FROM boards;",
            include_str!("../migrations/0015_canvas_boards.sql")
        );
        assert!(
            apply_migration(
                &mut connection,
                CANVAS_BOARDS_MIGRATION_VERSION,
                &faulty_migration
            )
            .is_err()
        );
        assert_eq!(
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(0))?,
            FILE_TYPE_DETECTION_CACHE_MIGRATION_VERSION
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('boards') WHERE name IN ('root_id', 'is_default')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            0
        );
        drop(connection);

        let reopened = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            reopened.connection.query_row(
                "SELECT name FROM boards WHERE id = ?1 AND root_id IS NULL AND is_default = 0",
                [legacy_board_id],
                |row| row.get::<_, String>(0),
            )?,
            "Legacy"
        );
        assert_eq!(
            reopened.connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('roots') WHERE name = 'preferred_scan_depth'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            reopened.connection.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('active_root_scans') WHERE name = 'scan_depth'",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            1
        );
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        Ok(())
    }

    #[test]
    fn v17_source_query_migration_preserves_legacy_data_and_rolls_back_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let temporary = tempfile::tempdir()?;
        let database_path = temporary.path().join("catalog.sqlite3");
        let mut connection = prepare_v14_catalog(&database_path)?;
        apply_migration(
            &mut connection,
            CANVAS_BOARDS_MIGRATION_VERSION,
            include_str!("../migrations/0015_canvas_boards.sql"),
        )?;
        apply_migration(
            &mut connection,
            SCAN_SCOPE_MIGRATION_VERSION,
            include_str!("../migrations/0016_scan_scope.sql"),
        )?;
        let mut store = CatalogStore {
            connection,
            fts5_enabled: false,
            viewer_session_cache: crate::viewer_session::ValidationCache::default(),
        };
        let root_id = Uuid::new_v4();
        let asset_id = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root_id,
            path: temporary.path().join("library"),
            volume_id: None,
            created_at: 1,
        })?;
        store.upsert_asset(&test_asset(asset_id))?;
        // Seed the historical location contract; today's writer resets the v19 availability flag.
        let legacy_location = Uuid::new_v4();
        let relative_key = NativePathKey::from_relative_path(Path::new("image.jpg"))?;
        store.connection.execute(
            "INSERT INTO asset_locations (location_id, asset_id, root_id, relative_path, relative_path_key,
               relative_path_display, path_key_verified, byte_size, modified_at, last_seen_at, asset_id_search)
             VALUES (?1, ?2, ?3, 'image.jpg', ?4, 'image.jpg', 1, 100, 1, 1, ?5)",
            params![legacy_location, asset_id, root_id, relative_key.as_blob(), asset_id.to_string()],
        )?;
        // Seed the v16 fixture through its original SQL contract. The current note
        // writer also updates source-query revisions, whose tables arrive in v17.
        store.connection.execute(
            "INSERT INTO asset_metadata (asset_id, namespace, key, value_json)
             VALUES (?1, ?2, ?3, json_quote(?4))",
            params![
                asset_id,
                super::USER_NOTE_NAMESPACE,
                super::USER_NOTE_KEY,
                "Legacy note"
            ],
        )?;
        let edit = GeometryEdit::default().rotate_clockwise();
        store.save_geometry_edit(asset_id, &edit, 2)?;
        let rect = CanvasRect {
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 200.0,
        };
        let location_id = legacy_v16_browse_fixture(&store, root_id)?.assets[0].location_key;
        let legacy_board = Uuid::new_v4();
        store.connection.execute("INSERT INTO boards(id, name, created_at, updated_at, root_id, is_default) VALUES (?1, 'Canvas', 3, 3, ?2, 1)", params![legacy_board, root_id])?;
        store.connection.execute("INSERT INTO board_nodes(id, board_id, asset_id, location_id, node_kind, x, y, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, 'asset', ?5, ?6, ?7, ?8, 3)", params![Uuid::new_v4(), legacy_board, asset_id, location_id, rect.x, rect.y, rect.width, rect.height])?;
        let before = legacy_v16_browse_fixture(&store, root_id)?;
        let faulty = format!(
            "{}\nSELECT missing_column FROM roots;",
            include_str!("../migrations/0017_source_queries.sql")
        );
        assert!(apply_migration(&mut store.connection, SOURCE_QUERY_MIGRATION_VERSION, &faulty).is_err());
        assert_eq!(store.schema_version()?, SCAN_SCOPE_MIGRATION_VERSION);
        assert_eq!(store.connection.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name IN ('chosen_sources', 'source_queries', 'source_query_members', 'source_query_items')",
            [], |row| row.get::<_, i64>(0))?, 0);
        assert_eq!(legacy_v16_browse_fixture(&store, root_id)?, before);
        drop(store);
        let reopened = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(reopened.schema_version()?, CURRENT_SCHEMA_VERSION);
        assert!(reopened.chosen_sources()?.is_empty());
        assert_eq!(reopened.list_browse_assets(root_id, 0, 20)?, before);
        assert_eq!(reopened.asset_note(asset_id)?.as_deref(), Some("Legacy note"));
        assert_eq!(reopened.geometry_edit(asset_id)?, Some(edit));
        assert!(foreign_key_check_is_clean(&reopened.connection)?);
        reopened.quick_check()?;
        Ok(())
    }

    pub fn legacy_v16_browse_fixture(
        store: &CatalogStore,
        root_id: Uuid,
    ) -> Result<BrowsePage, CatalogError> {
        // Snapshot every legacy browse field with v16 SQL, so migration rollback assertions
        // do not accidentally depend on availability columns introduced by v19.
        let mut statement = store.connection.prepare(
            "SELECT assets.id, locations.root_id, COALESCE(roots.path_display, roots.path),
               locations.relative_path, assets.media_type, assets.width, assets.height,
               assets.rating, assets.favorite, assets.label, assets.missing, assets.geometry_revision,
               COALESCE(geometry.quarter_turns, 0), COALESCE(geometry.straighten_degrees, 0),
               geometry.crop_x, geometry.crop_y, geometry.crop_width, geometry.crop_height,
               NULL, locations.location_id, node.x, node.y, node.width, node.height
             FROM asset_locations locations JOIN roots ON roots.id = locations.root_id
             JOIN assets ON assets.id = locations.asset_id
             LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
             LEFT JOIN boards board ON board.root_id = locations.root_id AND board.is_default = 1
             LEFT JOIN board_nodes node ON node.board_id = board.id AND node.location_id = locations.location_id
             WHERE locations.root_id = ?1 AND locations.path_key_verified = 1 AND assets.missing = 0
             ORDER BY locations.relative_path COLLATE NOCASE, assets.id",
        )?;
        let stored = statement
            .query_map([root_id], |row| super::stored_browse_asset_from_row(row, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        let assets = stored
            .into_iter()
            .map(super::StoredBrowseAsset::try_into_browse_asset)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(BrowsePage {
            root_id,
            total: assets.len(),
            offset: 0,
            assets,
        })
    }

    fn write_scope_png(path: &Path, pixel: [u8; 4]) -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        ImageBuffer::from_pixel(8, 8, Rgba(pixel)).save_with_format(path, ImageFormat::Png)?;
        Ok(())
    }

    fn browse_by_relative_path<'a>(
        page: &'a BrowsePage,
        relative_path: &str,
    ) -> Option<&'a BrowseAssetRecord> {
        page.assets
            .iter()
            .find(|asset| asset.relative_path == relative_path)
    }

    #[test]
    fn direct_rescan_preserves_recursive_descendants_and_notes() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        write_scope_png(&root.join("sibling-a.png"), [10, 20, 30, 255])?;
        write_scope_png(&root.join("sibling-b.png"), [40, 50, 60, 255])?;
        write_scope_png(&root.join("sub/nested.png"), [70, 80, 90, 255])?;

        let mut store = CatalogStore::open_in_memory(true)?;
        let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
        let root_id = recursive.progress.root_id;
        let page = store.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(page.total, 3);
        let nested = browse_by_relative_path(&page, "sub/nested.png").ok_or("missing nested location")?;
        let nested_id = nested.asset_id;
        store.set_asset_note(nested_id, "keep nested note")?;
        store.update_asset_classifications(
            &[AssetClassificationUpdate {
                asset_id: nested_id,
                rating: 5,
                favorite: true,
                label: Some("blue".to_owned()),
            }],
            20,
        )?;

        let direct_options = atlas_library_scanner::ScanOptions {
            recursive: false,
            include_hidden: false,
            max_entries: None,
        };
        let direct = reconcile_directory_snapshot_with_options(&mut store, root, 30, direct_options)?;
        assert_eq!(direct.scan_depth, atlas_library_scanner::ScanDepth::Direct);
        let after = store.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(after.total, 3);
        let nested_after =
            browse_by_relative_path(&after, "sub/nested.png").ok_or("nested location disappeared")?;
        assert!(!nested_after.missing);
        assert_eq!(store.asset_note(nested_id)?, Some("keep nested note".to_owned()));
        let classified = after
            .assets
            .iter()
            .find(|asset| asset.asset_id == nested_id)
            .ok_or("nested classification missing")?;
        assert_eq!(classified.rating, 5);
        assert!(classified.favorite);
        assert_eq!(classified.label.as_deref(), Some("blue"));
        let last_depth: String = store.connection.query_row(
            "SELECT last_scan_depth FROM root_scan_state WHERE root_id = ?1",
            [root_id],
            |row| row.get(0),
        )?;
        assert_eq!(last_depth, "direct");
        let preferred: String = store.connection.query_row(
            "SELECT preferred_scan_depth FROM roots WHERE id = ?1",
            [root_id],
            |row| row.get(0),
        )?;
        assert_eq!(preferred, "direct");
        Ok(())
    }

    #[test]
    fn direct_rescan_reconciles_only_missing_direct_siblings() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        write_scope_png(&root.join("sibling-a.png"), [11, 21, 31, 255])?;
        write_scope_png(&root.join("sibling-b.png"), [41, 51, 61, 255])?;
        write_scope_png(&root.join("sub/nested.png"), [71, 81, 91, 255])?;

        let mut store = CatalogStore::open_in_memory(true)?;
        let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
        let root_id = recursive.progress.root_id;
        std::fs::remove_file(root.join("sibling-a.png"))?;

        let direct_options = atlas_library_scanner::ScanOptions {
            recursive: false,
            include_hidden: false,
            max_entries: None,
        };
        let summary_completion =
            reconcile_directory_snapshot_with_options(&mut store, root, 40, direct_options)?;
        assert_eq!(
            summary_completion.scan_depth,
            atlas_library_scanner::ScanDepth::Direct
        );
        let after = store.list_browse_assets(root_id, 0, 20)?;
        assert_eq!(after.total, 2);
        assert!(browse_by_relative_path(&after, "sibling-a.png").is_none());
        assert!(browse_by_relative_path(&after, "sibling-b.png").is_some());
        let nested = browse_by_relative_path(&after, "sub/nested.png").ok_or("nested should stay")?;
        assert!(!nested.missing);
        Ok(())
    }

    #[test]
    fn direct_rescan_restores_a_returned_file_with_the_same_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let archive = tempfile::tempdir()?;
        let root = directory.path();
        let path = root.join("keep.png");
        write_scope_png(&path, [2, 4, 6, 255])?;
        write_scope_png(&root.join("sub/nested.png"), [7, 8, 9, 255])?;
        let direct = atlas_library_scanner::ScanOptions {
            recursive: false,
            include_hidden: false,
            max_entries: None,
        };
        let mut store = CatalogStore::open_in_memory(true)?;
        let recursive = reconcile_directory_snapshot(&mut store, root, 10)?;
        let root_id = recursive.progress.root_id;
        let nested_id = {
            let page = store.list_browse_assets(root_id, 0, 10)?;
            browse_by_relative_path(&page, "sub/nested.png")
                .ok_or("missing nested asset")?
                .asset_id
        };
        reconcile_directory_snapshot_with_options(&mut store, root, 20, direct)?;
        let (asset_id, location_id) = {
            let page = store.list_browse_assets(root_id, 0, 10)?;
            let original = browse_by_relative_path(&page, "keep.png").ok_or("missing keep.png")?;
            (original.asset_id, original.location_key)
        };
        store.update_asset_classification(asset_id, 5, true, Some("red"), 21)?;
        store.set_asset_note(asset_id, "Persiste après retour")?;
        let edit = GeometryEdit::default().rotate_clockwise();
        store.save_geometry_edit(asset_id, &edit, 22)?;

        std::fs::rename(&path, archive.path().join("keep.png"))?;
        reconcile_directory_snapshot_with_options(&mut store, root, 30, direct)?;
        let while_missing = store.list_browse_assets(root_id, 0, 10)?;
        assert!(browse_by_relative_path(&while_missing, "keep.png").is_none());
        let nested_while_missing =
            browse_by_relative_path(&while_missing, "sub/nested.png").ok_or("nested disappeared")?;
        assert_eq!(nested_while_missing.asset_id, nested_id);
        assert!(!nested_while_missing.missing);

        std::fs::rename(archive.path().join("keep.png"), &path)?;
        reconcile_directory_snapshot_with_options(&mut store, root, 50, direct)?;
        let returned = store.list_browse_assets(root_id, 0, 10)?;
        let keep = browse_by_relative_path(&returned, "keep.png").ok_or("keep.png did not return")?;
        assert_eq!(keep.asset_id, asset_id);
        assert_eq!(keep.location_key, location_id);
        assert_eq!(keep.rating, 5);
        assert!(keep.favorite);
        assert_eq!(keep.label.as_deref(), Some("red"));
        assert!(!keep.missing);
        assert_eq!(keep.quarter_turns, 1);
        assert_eq!(
            store.asset_note(asset_id)?,
            Some("Persiste après retour".to_owned())
        );
        let nested = browse_by_relative_path(&returned, "sub/nested.png").ok_or("nested disappeared")?;
        assert_eq!(nested.asset_id, nested_id);
        assert!(!nested.missing);
        Ok(())
    }

    #[test]
    fn scan_completion_rejects_a_mismatched_filesystem_scope() -> Result<(), Box<dyn std::error::Error>> {
        use atlas_library_scanner::{ScanOptions, ScanSession};

        let directory = tempfile::tempdir()?;
        write_scope_png(&directory.path().join("photo.png"), [1, 2, 3, 255])?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let mut session = ScanSession::start(directory.path(), ScanOptions::default())?;
        store.begin_scan_at_with_depth(
            &session.progress(),
            10,
            110,
            atlas_library_scanner::ScanDepth::Direct,
        )?;
        while let Some(batch) = session.next_batch(256) {
            store.apply_scan_batch_at(&batch, 11, 111)?;
        }
        let completion = session.finish()?;
        let Err(error) = store.complete_scan_at(&completion, 12) else {
            return Err("recursive completion must not close a direct lease".into());
        };
        assert!(matches!(
            error,
            CatalogError::ScanScopeConflict { scan_id } if scan_id == completion.progress.scan_id
        ));
        Ok(())
    }

    #[test]
    fn claimed_extension_is_conservative_for_compounds_and_canonical_for_simple_ascii()
    -> Result<(), Box<dyn std::error::Error>> {
        for (name, expected) in [
            ("photo.JPG", Some("jpg")),
            ("tar.gz", None),
            ("photo.final.jpg", None),
            (".hidden", None),
        ] {
            let key = NativePathKey::from_relative_path(Path::new(name))?;
            assert_eq!(claimed_extension_for_relative_path(&key)?.as_deref(), expected);
        }
        Ok(())
    }

    fn insert_pending_generation_root(
        store: &mut CatalogStore,
        ordinal: u128,
        authoritative: bool,
    ) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
        let root_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(1));
        let asset_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(2));
        let location_id = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(3));
        let generation = Uuid::from_u128(ordinal.saturating_mul(4).saturating_add(4));
        #[cfg(unix)]
        let root_path = PathBuf::from(format!("/private/infinite-viewer-pending-{ordinal}"));
        #[cfg(windows)]
        let root_path = PathBuf::from(format!(r"C:\infinite-viewer-pending-{ordinal}"));
        let root_key = NativePathKey::from_absolute_path(&root_path)?;
        let relative_display = "image.png";
        let relative_key = NativePathKey::from_relative_path(Path::new(relative_display))?;
        #[cfg(unix)]
        let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Unix {
            device: 1,
            inode: u64::try_from(ordinal.saturating_add(1))?,
        })?;
        #[cfg(windows)]
        let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: ordinal.saturating_add(1).to_be_bytes(),
        })?;
        let transaction = store.connection.transaction()?;
        transaction.execute(
            "INSERT INTO roots (
               id, path, created_at, path_key, path_display, path_key_verified
             ) VALUES (?1, ?2, 1, ?3, ?2, 1)",
            params![root_id, root_key.display_lossy(), root_key.as_blob()],
        )?;
        transaction.execute(
            "INSERT INTO assets (id, media_type, created_at, updated_at)
             VALUES (?1, 'image/png', 1, 1)",
            [asset_id],
        )?;
        transaction.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at,
               discovered_count, issue_count, last_completed_scan_id
             ) VALUES (?1, 1, 2, 1, 0, ?2)",
            params![root_id, authoritative.then_some(generation)],
        )?;
        transaction.execute(
            "INSERT INTO asset_locations (
               location_id, asset_id, root_id, relative_path, relative_path_key,
               relative_path_display, file_id_key, path_key_verified, byte_size,
               modified_at, modified_at_seconds, modified_at_nanoseconds,
               last_seen_at, asset_id_search
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, 1, 1, 1000, 1, 1, 1, ?7)",
            params![
                location_id,
                asset_id,
                root_id,
                relative_display,
                relative_key.as_blob(),
                file_id.as_blob(),
                asset_id.to_string(),
            ],
        )?;
        transaction.commit()?;
        Ok((root_id, generation))
    }

    async fn publish_pending_generation_hit(
        store: &mut CatalogStore,
        root_id: Uuid,
        generation: Uuid,
        descriptor: &DetectorDescriptor,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let page = store.list_file_type_candidates(root_id, descriptor, generation, None, 1)?;
        let candidate = page.candidates.first().ok_or("missing file type candidate")?;
        let detected = detect_file_type_candidate(candidate, descriptor).await?;
        let status = store.publish_file_type_detection(
            root_id,
            generation,
            candidate.relative_path_key(),
            candidate.claimed_extension(),
            candidate.fingerprint(),
            descriptor,
            &detected,
        )?;
        if status != FileTypeDetectionPublishStatus::Stored {
            return Err("file type fixture publication was stale".into());
        }
        Ok(())
    }

    #[tokio::test]
    async fn pending_generations_are_authoritative_model_scoped_ordered_and_keyset_paginated()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let descriptor_a = file_type_descriptor("resume-model-a")?;
        let descriptor_b = file_type_descriptor("resume-model-b")?;
        let mut fixtures = Vec::new();
        for ordinal in 1..=6 {
            fixtures.push(insert_pending_generation_root(&mut store, ordinal, true)?);
        }
        let unsafe_root = insert_pending_generation_root(&mut store, 7, false)?.0;
        publish_pending_generation_hit(&mut store, fixtures[1].0, fixtures[1].1, &descriptor_a).await?;
        publish_pending_generation_hit(&mut store, fixtures[2].0, fixtures[2].1, &descriptor_b).await?;

        let expected_a = fixtures
            .iter()
            .copied()
            .filter(|(root_id, _)| *root_id != fixtures[1].0)
            .collect::<Vec<_>>();
        let mut cursor = None;
        let mut observed = Vec::new();
        loop {
            let page = store.list_file_type_pending_generations(&descriptor_a, cursor, 2)?;
            observed.extend(
                page.generations
                    .iter()
                    .map(|entry| (entry.root_id, entry.generation)),
            );
            let Some(next) = page.next_after_root_id else {
                break;
            };
            cursor = Some(next);
        }
        assert_eq!(observed, expected_a);
        assert!(observed.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(!observed.iter().any(|(root_id, _)| *root_id == unsafe_root));

        let page_b = store.list_file_type_pending_generations(&descriptor_b, None, 128)?;
        assert!(
            !page_b
                .generations
                .iter()
                .any(|entry| entry.root_id == fixtures[2].0)
        );
        assert!(
            page_b
                .generations
                .iter()
                .any(|entry| entry.root_id == fixtures[1].0)
        );
        assert!(matches!(
            store.list_file_type_pending_generations(&descriptor_a, None, 0),
            Err(CatalogError::InvalidFileTypePendingGenerationQuery)
        ));
        assert!(matches!(
            store.list_file_type_pending_generations(&descriptor_a, None, 129),
            Err(CatalogError::InvalidFileTypePendingGenerationQuery)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn pending_generation_and_candidate_loader_agree_on_claimed_extension_corruption()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let descriptor = file_type_descriptor("claim-fence")?;
        let (root_id, generation) = insert_pending_generation_root(&mut store, 1, true)?;
        publish_pending_generation_hit(&mut store, root_id, generation, &descriptor).await?;
        assert!(
            store
                .list_file_type_pending_generations(&descriptor, None, 8)?
                .generations
                .is_empty()
        );

        store.connection.execute(
            "UPDATE file_type_detections
             SET claimed_extension = 'jpg'
             WHERE root_id = ?1",
            [root_id],
        )?;

        let pending = store.list_file_type_pending_generations(&descriptor, None, 8)?;
        assert_eq!(
            pending.generations,
            [super::FileTypePendingGeneration { root_id, generation }]
        );
        let candidates = store.list_file_type_candidates(root_id, &descriptor, generation, None, 8)?;
        assert_eq!(candidates.candidates.len(), 1);
        assert_eq!(candidates.candidates[0].claimed_extension(), Some("png"));
        Ok(())
    }

    #[test]
    fn pending_generation_resume_api_is_available_after_v13_migration()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let database_path = directory.path().join("catalog.sqlite3");
        drop(prepare_v13_catalog(&database_path)?);
        let mut store = CatalogStore::open(&CatalogStoreConfig {
            database_path,
            enable_wal: false,
            enable_fts5: false,
        })?;
        let (root_id, generation) = insert_pending_generation_root(&mut store, 1, true)?;
        let page = store.list_file_type_pending_generations(&file_type_descriptor("migrated")?, None, 8)?;
        assert_eq!(
            page.generations,
            [super::FileTypePendingGeneration { root_id, generation }]
        );
        assert_eq!(store.schema_version()?, CURRENT_SCHEMA_VERSION);
        store.quick_check()?;
        Ok(())
    }

    #[test]
    fn pending_generation_resweep_observes_generation_changes_across_pages()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = insert_pending_generation_root(&mut store, 1, true)?;
        let second = insert_pending_generation_root(&mut store, 2, true)?;
        let descriptor = file_type_descriptor("race")?;
        let first_page = store.list_file_type_pending_generations(&descriptor, None, 1)?;
        assert_eq!(first_page.generations[0].root_id, first.0);
        let next = first_page.next_after_root_id.ok_or("missing resume cursor")?;
        let replacement_first = Uuid::from_u128(u128::MAX - 1);
        let replacement_second = Uuid::from_u128(u128::MAX);
        store.connection.execute(
            "UPDATE root_scan_state SET last_completed_scan_id = ?2 WHERE root_id = ?1",
            params![first.0, replacement_first],
        )?;
        store.connection.execute(
            "UPDATE root_scan_state SET last_completed_scan_id = ?2 WHERE root_id = ?1",
            params![second.0, replacement_second],
        )?;
        let second_page = store.list_file_type_pending_generations(&descriptor, Some(next), 1)?;
        assert_eq!(
            second_page.generations,
            [super::FileTypePendingGeneration {
                root_id: second.0,
                generation: replacement_second,
            }]
        );
        let resweep = store.list_file_type_pending_generations(&descriptor, None, 1)?;
        assert_eq!(resweep.generations[0].generation, replacement_first);
        Ok(())
    }

    fn pending_generation_sweep_vm_steps(root_count: usize) -> Result<u64, Box<dyn std::error::Error>> {
        let mut store = CatalogStore::open_in_memory(true)?;
        for ordinal in 1..=root_count {
            insert_pending_generation_root(&mut store, u128::try_from(ordinal)?, true)?;
        }
        let callbacks = Arc::new(AtomicU64::new(0));
        let observed = Arc::clone(&callbacks);
        store.connection.progress_handler(
            100,
            Some(move || {
                observed.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )?;
        let descriptor = file_type_descriptor("resume-perf")?;
        let mut cursor = None;
        let mut count = 0_usize;
        loop {
            let page = store.list_file_type_pending_generations(&descriptor, cursor, 128)?;
            count = count.saturating_add(page.generations.len());
            let Some(next) = page.next_after_root_id else {
                break;
            };
            cursor = Some(next);
        }
        store.connection.progress_handler(0, None::<fn() -> bool>)?;
        assert_eq!(count, root_count);
        Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
    }

    fn cached_pending_generation_vm_steps(
        location_count: usize,
        leave_last_miss: bool,
    ) -> Result<u64, Box<dyn std::error::Error>> {
        let (store, root_id, _generation) = file_type_candidate_store(location_count)?;
        let descriptor = file_type_descriptor("resume-cached-perf")?;
        store.connection.execute(
            "INSERT INTO file_type_detections (
               location_id, root_id, relative_path_key, claimed_extension, file_id_key,
               byte_size, modified_at_seconds, modified_at_nanoseconds,
               detector_id, adapter_version, model_version, detector_mode,
               label, mime_type, type_group, score, decision, extension_assessment,
               created_at_ms, updated_at_ms
             )
             SELECT location_id, root_id, relative_path_key, 'png', file_id_key,
                    byte_size, modified_at_seconds, modified_at_nanoseconds,
                    ?1, ?2, ?3, ?4, 'png', 'image/png', 'image', 1000000,
                    'trusted', 'match', 1, 1
             FROM asset_locations
             WHERE root_id = ?5",
            params![
                descriptor.detector_id(),
                descriptor.adapter_version(),
                descriptor.model_version(),
                descriptor.mode(),
                root_id,
            ],
        )?;
        if leave_last_miss {
            store.connection.execute(
                "DELETE FROM file_type_detections
                 WHERE location_id = (
                   SELECT MAX(location_id) FROM asset_locations WHERE root_id = ?1
                 )",
                [root_id],
            )?;
        }
        let callbacks = Arc::new(AtomicU64::new(0));
        let observed = Arc::clone(&callbacks);
        store.connection.progress_handler(
            100,
            Some(move || {
                observed.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )?;
        let pending = store.list_file_type_pending_generations(&descriptor, None, 128)?;
        store.connection.progress_handler(0, None::<fn() -> bool>)?;
        assert_eq!(pending.generations.is_empty(), !leave_last_miss);
        Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
    }

    #[test]
    fn pending_generation_cursor_range_seeks_and_sweep_growth_is_linear()
    -> Result<(), Box<dyn std::error::Error>> {
        let (store, root_id, _generation) = file_type_candidate_store(1)?;
        let descriptor = file_type_descriptor("explain")?;
        let explain = format!(
            "EXPLAIN QUERY PLAN {}",
            super::FILE_TYPE_PENDING_GENERATIONS_AFTER_SQL
        );
        let details = store
            .connection
            .prepare(&explain)?
            .query_map(
                params![
                    root_id,
                    descriptor.detector_id(),
                    descriptor.adapter_version(),
                    descriptor.model_version(),
                    descriptor.mode(),
                    2_i64,
                ],
                |row| row.get::<_, String>(3),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            details.iter().any(|detail| detail.contains("root_id>?")),
            "pending generation cursor must use a root ID range seek: {details:?}"
        );
        let small = pending_generation_sweep_vm_steps(500)?;
        let large = pending_generation_sweep_vm_steps(1_000)?;
        assert!(
            large <= small.saturating_mul(3),
            "doubling pending roots must remain linear: 500 used {small} VM steps, 1000 used {large}"
        );
        for leave_last_miss in [false, true] {
            let small = cached_pending_generation_vm_steps(5_000, leave_last_miss)?;
            let large = cached_pending_generation_vm_steps(10_000, leave_last_miss)?;
            assert!(
                large <= small.saturating_mul(3),
                "doubling a cached root must remain linear (late miss={leave_last_miss}): 5k used {small} VM steps, 10k used {large}"
            );
        }
        Ok(())
    }

    fn file_type_candidate_store(
        location_count: usize,
    ) -> Result<(CatalogStore, Uuid, Uuid), Box<dyn std::error::Error>> {
        #[cfg(unix)]
        let root_path = Path::new("/private/infinite-viewer-file-type-benchmark");
        #[cfg(windows)]
        let root_path = Path::new(r"C:\infinite-viewer-file-type-benchmark");
        let root_key = NativePathKey::from_absolute_path(root_path)?;
        let root_id = Uuid::from_u128(u128::MAX - 2);
        let asset_id = Uuid::from_u128(u128::MAX - 1);
        let scan_id = Uuid::from_u128(u128::MAX);
        #[cfg(unix)]
        let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Unix { device: 1, inode: 1 })?;
        #[cfg(windows)]
        let file_id = NativeFileIdKey::from_parts(NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [1; 16],
        })?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let transaction = store.connection.transaction()?;
        transaction.execute(
            "INSERT INTO roots (
               id, path, created_at, path_key, path_display, path_key_verified
             ) VALUES (?1, ?2, 1, ?3, ?2, 1)",
            params![root_id, root_key.display_lossy(), root_key.as_blob()],
        )?;
        transaction.execute(
            "INSERT INTO assets (id, media_type, created_at, updated_at)
             VALUES (?1, 'image/png', 1, 1)",
            [asset_id],
        )?;
        transaction.execute(
            "INSERT INTO root_scan_state (
               root_id, last_scan_started_at, last_scan_completed_at,
               discovered_count, issue_count, last_completed_scan_id
             ) VALUES (?1, 1, 2, ?2, 0, ?3)",
            params![root_id, i64::try_from(location_count)?, scan_id],
        )?;
        {
            let mut insert = transaction.prepare(
                "INSERT INTO asset_locations (
                   location_id, asset_id, root_id, relative_path, relative_path_key,
                   relative_path_display, file_id_key, path_key_verified, byte_size,
                   modified_at, modified_at_seconds, modified_at_nanoseconds,
                   last_seen_at, asset_id_search
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, 1, 1, 1, 1, 1, 1, ?7)",
            )?;
            for index in 0..location_count {
                let display = format!("candidate-{index:05}.png");
                let relative_path_key = NativePathKey::from_relative_path(Path::new(&display))?;
                insert.execute(params![
                    Uuid::from_u128(u128::try_from(index)?.saturating_add(1)),
                    asset_id,
                    root_id,
                    display,
                    relative_path_key.as_blob(),
                    file_id.as_blob(),
                    asset_id.to_string(),
                ])?;
            }
        }
        transaction.commit()?;
        Ok((store, root_id, scan_id))
    }

    fn file_type_candidate_sweep_vm_steps(location_count: usize) -> Result<u64, Box<dyn std::error::Error>> {
        let (store, root_id, scan_id) = file_type_candidate_store(location_count)?;
        let descriptor = file_type_descriptor("vm-steps")?;
        let callbacks = Arc::new(AtomicU64::new(0));
        let observed_callbacks = Arc::clone(&callbacks);
        store.connection.progress_handler(
            100,
            Some(move || {
                observed_callbacks.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )?;
        let mut cursor = None;
        let mut seen = 0_usize;
        loop {
            let page = store.list_file_type_candidates(root_id, &descriptor, scan_id, cursor, 128)?;
            seen = seen.saturating_add(page.candidates.len());
            let Some(next) = page.next_after_location_id else {
                break;
            };
            cursor = Some(next);
        }
        store.connection.progress_handler(0, None::<fn() -> bool>)?;
        assert_eq!(seen, location_count);
        Ok(callbacks.load(Ordering::Relaxed).saturating_mul(100))
    }

    #[test]
    fn file_type_cursor_uses_index_range_and_ten_thousand_sweep_is_linear()
    -> Result<(), Box<dyn std::error::Error>> {
        let (store, root_id, _scan_id) = file_type_candidate_store(2)?;
        let explain = format!("EXPLAIN QUERY PLAN {}", super::FILE_TYPE_CANDIDATES_AFTER_SQL);
        let details = store
            .connection
            .prepare(&explain)?
            .query_map(params![root_id, Uuid::from_u128(1), 129_i64], |row| {
                row.get::<_, String>(3)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            details.iter().any(|detail| {
                detail.contains("asset_locations_root_location_unique") && detail.contains("location_id>?")
            }),
            "cursor query must use a location ID range seek: {details:?}"
        );

        let small = file_type_candidate_sweep_vm_steps(5_000)?;
        let large = file_type_candidate_sweep_vm_steps(10_000)?;
        assert!(
            large <= small.saturating_mul(3),
            "doubling the candidate sweep must remain linear: 5k used {small} VM steps, 10k used {large}"
        );
        Ok(())
    }

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "one end-to-end cache test keeps every independent stale fence visible"
    )]
    async fn file_type_cache_is_exact_model_scoped_and_fail_closed() -> Result<(), Box<dyn std::error::Error>>
    {
        use image::{ImageBuffer, ImageFormat, Rgb};

        let directory = tempfile::tempdir()?;
        ImageBuffer::from_pixel(7, 5, Rgb([2_u8, 4, 6]))
            .save_with_format(directory.path().join("photo.JPG"), ImageFormat::Jpeg)?;
        let mut store = CatalogStore::open_in_memory(true)?;
        let first = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let descriptor = file_type_descriptor("model-a")?;
        assert!(matches!(
            store.list_file_type_candidates(
                first.progress.root_id,
                &descriptor,
                first.progress.scan_id,
                None,
                0,
            ),
            Err(CatalogError::InvalidFileTypeCandidateQuery)
        ));
        assert!(matches!(
            store.list_file_type_candidates(
                first.progress.root_id,
                &descriptor,
                first.progress.scan_id,
                None,
                129,
            ),
            Err(CatalogError::InvalidFileTypeCandidateQuery)
        ));
        let page = store.list_file_type_candidates(
            first.progress.root_id,
            &descriptor,
            first.progress.scan_id,
            None,
            8,
        )?;
        assert_eq!(page.candidates.len(), 1);
        let candidate = &page.candidates[0];
        assert_eq!(candidate.claimed_extension(), Some("jpg"));
        let debug = format!("{candidate:?}");
        assert!(!debug.contains("photo.JPG"));
        assert!(debug.contains("[redacted]"));

        let failed_request_id = Uuid::new_v4();
        let failed_request = FileTypeDetectionRequest::new(
            failed_request_id,
            candidate.location_id(),
            candidate.absolute_path().clone(),
            candidate.fingerprint().clone(),
            candidate.claimed_extension().map(ToOwned::to_owned),
        )?;
        let failed_detector = FakeFileTypeDetector::scripted(
            descriptor.clone(),
            [(
                failed_request_id,
                FakeDetectionResponse::failed(DetectorErrorKind::Internal),
            )],
        );
        let failed_runner =
            FileTypeDetectionRunner::new(FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)?);
        assert!(matches!(
            failed_runner
                .detect(
                    &failed_detector,
                    &failed_request,
                    &DetectionCancellation::default(),
                )
                .await,
            FileTypeDetectionOutcome::NotDetected(_)
        ));
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM file_type_detections", [], |row| row
                    .get::<_, i64>(0))?,
            0,
            "failed outcomes cannot be published"
        );

        let detected = detect_file_type_candidate(candidate, &descriptor).await?;
        assert_eq!(
            store.publish_file_type_detection(
                first.progress.root_id,
                first.progress.scan_id,
                candidate.relative_path_key(),
                candidate.claimed_extension(),
                candidate.fingerprint(),
                &descriptor,
                &detected,
            )?,
            FileTypeDetectionPublishStatus::Stored
        );
        let stored = store
            .get_current_file_type_detection(first.progress.root_id, candidate.location_id(), &descriptor)?
            .ok_or(CatalogError::MalformedFileTypeDetection)?;
        assert_eq!(stored.label, "png");
        assert_eq!(
            store.connection.query_row(
                "SELECT claimed_extension FROM file_type_detections WHERE location_id = ?1",
                [candidate.location_id()],
                |row| row.get::<_, String>(0),
            )?,
            "jpg"
        );
        assert!(
            store
                .list_file_type_candidates(
                    first.progress.root_id,
                    &descriptor,
                    first.progress.scan_id,
                    None,
                    8,
                )?
                .candidates
                .is_empty()
        );
        let model_b = file_type_descriptor("model-b")?;
        assert_eq!(
            store
                .list_file_type_candidates(
                    first.progress.root_id,
                    &model_b,
                    first.progress.scan_id,
                    None,
                    8,
                )?
                .candidates
                .len(),
            1
        );

        assert!(
            store
                .connection
                .execute(
                    "UPDATE file_type_detections
                     SET claimed_extension = NULL, extension_assessment = 'mismatch'",
                    [],
                )
                .is_err()
        );
        assert!(
            store
                .connection
                .execute(
                    "UPDATE file_type_detections
                     SET decision = 'generic_fallback', extension_assessment = 'mismatch'",
                    [],
                )
                .is_err()
        );

        let second = reconcile_directory_snapshot(&mut store, directory.path(), 30)?;
        assert!(matches!(
            store.list_file_type_candidates(
                first.progress.root_id,
                &descriptor,
                first.progress.scan_id,
                None,
                8,
            ),
            Err(CatalogError::FileTypeScanGenerationStale { .. })
        ));
        assert!(
            store
                .get_current_file_type_detection(
                    second.progress.root_id,
                    candidate.location_id(),
                    &descriptor
                )?
                .is_some(),
            "unchanged exact evidence keeps cache valid across scans"
        );

        let changed_path_key = NativePathKey::from_relative_path(Path::new("renamed.JPG"))?;
        store.connection.execute(
            "UPDATE asset_locations SET relative_path_key = ?2 WHERE location_id = ?1",
            params![candidate.location_id(), changed_path_key.as_blob()],
        )?;
        assert!(
            store
                .get_current_file_type_detection(
                    second.progress.root_id,
                    candidate.location_id(),
                    &descriptor
                )?
                .is_none()
        );
        assert_eq!(
            store.publish_file_type_detection(
                second.progress.root_id,
                second.progress.scan_id,
                candidate.relative_path_key(),
                candidate.claimed_extension(),
                candidate.fingerprint(),
                &descriptor,
                &detected,
            )?,
            FileTypeDetectionPublishStatus::Stale
        );
        store.connection.execute(
            "UPDATE asset_locations SET relative_path_key = ?2 WHERE location_id = ?1",
            params![candidate.location_id(), candidate.relative_path_key().as_blob()],
        )?;

        store.connection.execute(
            "UPDATE asset_locations
             SET modified_at_nanoseconds = (modified_at_nanoseconds + 1) % 1000000000
             WHERE location_id = ?1",
            [candidate.location_id()],
        )?;
        assert!(
            store
                .get_current_file_type_detection(
                    second.progress.root_id,
                    candidate.location_id(),
                    &descriptor
                )?
                .is_none()
        );
        assert_eq!(
            store.publish_file_type_detection(
                second.progress.root_id,
                second.progress.scan_id,
                candidate.relative_path_key(),
                candidate.claimed_extension(),
                candidate.fingerprint(),
                &descriptor,
                &detected,
            )?,
            FileTypeDetectionPublishStatus::Stale
        );

        store
            .connection
            .execute_batch("PRAGMA ignore_check_constraints = ON;")?;
        store.connection.execute(
            "UPDATE file_type_detections SET score = 1000001 WHERE location_id = ?1",
            [candidate.location_id()],
        )?;
        store
            .connection
            .execute_batch("PRAGMA ignore_check_constraints = OFF;")?;
        assert!(matches!(
            store.get_current_file_type_detection(
                second.progress.root_id,
                candidate.location_id(),
                &descriptor
            ),
            Err(CatalogError::MalformedFileTypeDetection)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn file_type_candidate_keyset_pagination_has_no_skip_and_hardlinks_are_independent()
    -> Result<(), Box<dyn std::error::Error>> {
        use image::{ImageBuffer, ImageFormat, Rgba};

        let directory = tempfile::tempdir()?;
        let first = directory.path().join("image-000.png");
        ImageBuffer::from_pixel(2, 2, Rgba([1_u8, 2, 3, 255])).save_with_format(&first, ImageFormat::Png)?;
        for index in 1..140 {
            std::fs::copy(&first, directory.path().join(format!("image-{index:03}.png")))?;
        }
        #[cfg(unix)]
        std::fs::hard_link(&first, directory.path().join("hardlink.png"))?;

        let mut store = CatalogStore::open_in_memory(true)?;
        let completion = reconcile_directory_snapshot(&mut store, directory.path(), 10)?;
        let descriptor = file_type_descriptor("pagination")?;
        let expected = if cfg!(unix) { 141 } else { 140 };
        let mut cursor = None;
        let mut location_ids = Vec::new();
        loop {
            let page = store.list_file_type_candidates(
                completion.progress.root_id,
                &descriptor,
                completion.progress.scan_id,
                cursor,
                17,
            )?;
            let next = page.next_after_location_id;
            for candidate in page.candidates {
                location_ids.push(candidate.location_id());
                let detected = detect_file_type_candidate(&candidate, &descriptor).await?;
                assert_eq!(
                    store.publish_file_type_detection(
                        completion.progress.root_id,
                        completion.progress.scan_id,
                        candidate.relative_path_key(),
                        candidate.claimed_extension(),
                        candidate.fingerprint(),
                        &descriptor,
                        &detected,
                    )?,
                    FileTypeDetectionPublishStatus::Stored
                );
            }
            let Some(next) = next else {
                break;
            };
            cursor = Some(next);
        }
        assert_eq!(location_ids.len(), expected);
        let unique = location_ids
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(unique.len(), expected);
        assert!(location_ids.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            store
                .list_file_type_candidates(
                    completion.progress.root_id,
                    &descriptor,
                    completion.progress.scan_id,
                    None,
                    128,
                )?
                .candidates
                .is_empty(),
            "publishing while sweeping never skips or repeats a miss"
        );

        #[cfg(unix)]
        {
            let hardlink_file_id = store.connection.query_row(
                "SELECT file_id_key FROM asset_locations
                 WHERE root_id = ?1 AND relative_path_display = 'hardlink.png'",
                [completion.progress.root_id],
                |row| row.get::<_, Vec<u8>>(0),
            )?;
            let hardlink_location_ids = store
                .connection
                .prepare(
                    "SELECT location_id FROM asset_locations
                     WHERE root_id = ?1 AND file_id_key = ?2 ORDER BY location_id",
                )?
                .query_map(params![completion.progress.root_id, &hardlink_file_id], |row| {
                    row.get::<_, Uuid>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            assert_eq!(hardlink_location_ids.len(), 2);
            assert!(
                hardlink_location_ids
                    .iter()
                    .all(|location_id| location_ids.contains(location_id)),
                "each hardlink location owns an independent cache row"
            );
            assert_eq!(
                store.connection.query_row(
                    "SELECT COUNT(*) FROM asset_locations
                     WHERE root_id = ?1 AND file_id_key = ?2",
                    params![completion.progress.root_id, &hardlink_file_id],
                    |row| row.get::<_, i64>(0),
                )?,
                2
            );
        }
        Ok(())
    }
}
