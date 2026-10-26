use serde::{Deserialize, Serialize};
use viewport_engine::LayoutMode;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PhotoBackground {
    #[default]
    Theme,
    Black,
    Checker,
}

impl PhotoBackground {
    #[must_use]
    pub const fn draws_checker(self, layout_mode: LayoutMode) -> bool {
        matches!(self, Self::Checker) && matches!(layout_mode, LayoutMode::Focus | LayoutMode::Compare)
    }
}

#[must_use]
pub const fn photo_background_clear_srgb(
    theme: ThemeMode,
    photo_background: PhotoBackground,
    layout_mode: LayoutMode,
) -> [u8; 3] {
    if matches!(photo_background, PhotoBackground::Black)
        && matches!(layout_mode, LayoutMode::Focus | LayoutMode::Compare)
    {
        return [0, 0, 0];
    }
    match theme {
        ThemeMode::Dark => [17, 17, 16],
        ThemeMode::Light => [237, 237, 232],
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportSyncPayload {
    pub window_width: f32,
    pub window_height: f32,
    pub viewport: ViewportRect,
    pub dpi_scale: f32,
    pub layout_mode: LayoutMode,
    pub theme: ThemeMode,
    #[serde(default)]
    pub photo_background: PhotoBackground,
    pub instance_count: u32,
    #[serde(default)]
    pub reduced_motion: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportSyncResult {
    pub ready: bool,
    pub backend: String,
    pub adapter: String,
    pub renderer_generation: u64,
    pub instance_count: u32,
    pub frame_index: u64,
    pub last_frame_cpu_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewIngestResult {
    pub viewport: ViewportSyncResult,
    pub cache_path: Option<String>,
    pub cache_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportBenchmarkSnapshot {
    pub frame_index: u64,
    pub instance_count: u32,
    pub frame_cpu_ms: f64,
    pub frame_sample_count: u32,
    pub frame_cpu_p50_ms: f64,
    pub frame_cpu_p95_ms: f64,
    pub frame_cpu_p99_ms: f64,
    pub frame_cpu_max_ms: f64,
    pub upload_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "viewport scene assets are a wire snapshot of independent UI flags, not a state machine"
)]
pub struct ViewportSceneAsset {
    pub item_id: String,
    pub asset_id: String,
    #[serde(default)]
    pub resource: Option<ViewportSceneResource>,
    pub layout_index: usize,
    pub aspect_ratio: f32,
    pub quarter_turns: u8,
    pub straighten_degrees: f32,
    pub crop_rect: [f32; 4],
    pub crop_editing: bool,
    pub crop_aspect_ratio: Option<f32>,
    pub canvas_rect: Option<[f64; 4]>,
    #[serde(default)]
    pub canvas_rotation_degrees: f64,
    pub selected: bool,
    pub active: bool,
    pub accessibility_label: String,
    #[serde(default)]
    pub source_width: Option<u32>,
    #[serde(default)]
    pub source_height: Option<u32>,
    #[serde(default)]
    pub vector: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportSceneResource {
    pub root_id: String,
    pub location_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportScenePayload {
    #[serde(default)]
    pub catalog_context: Option<ViewportCatalogContext>,
    #[serde(default)]
    pub source_query_context: Option<ViewportSourceQueryContext>,
    #[serde(default)]
    pub board_context: Option<ViewportBoardContext>,
    pub total_assets: usize,
    pub window_offset: usize,
    pub window_limit: usize,
    pub assets: Vec<ViewportSceneAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportSourceQueryContext {
    pub query_id: String,
    pub revision: u64,
    pub filter: BrowseClassificationFilterPayload,
    #[serde(default)]
    pub sort: BrowseSortPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportBoardContext {
    pub board_id: String,
    pub revision: u64,
}

/// Native content scope; a query UUID never stands in for a catalogue root UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewportContentContext {
    Catalog(ViewportCatalogContext),
    SourceQuery(ViewportSourceQueryContext),
    Board(ViewportBoardContext),
}

/// A scene payload that claims more than one content scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("viewport scene must have one content context")]
pub struct ConflictingContentContext;

/// Callers that still carry `String` errors, such as the frozen V1 shell, keep using `?`.
impl From<ConflictingContentContext> for String {
    fn from(error: ConflictingContentContext) -> Self {
        error.to_string()
    }
}

impl ViewportScenePayload {
    /// # Errors
    /// Rejects a scene claiming two incompatible content scopes.
    pub fn content_context(&self) -> Result<Option<ViewportContentContext>, ConflictingContentContext> {
        match (
            &self.catalog_context,
            &self.source_query_context,
            &self.board_context,
        ) {
            (Some(root), None, None) => Ok(Some(ViewportContentContext::Catalog(root.clone()))),
            (None, Some(query), None) => Ok(Some(ViewportContentContext::SourceQuery(query.clone()))),
            (None, None, Some(board)) => Ok(Some(ViewportContentContext::Board(board.clone()))),
            (None, None, None) => Ok(None),
            _ => Err(ConflictingContentContext),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCatalogContext {
    pub root_id: String,
    pub collection_id: Option<String>,
    pub filter: BrowseClassificationFilterPayload,
    #[serde(default)]
    pub sort: BrowseSortPayload,
    #[serde(default)]
    pub folder_prefix: Option<String>,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportGridDensityPayload {
    pub target_height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportGridNavigatePayload {
    pub direction: viewport_engine::GridDirection,
    pub current_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportGridNavigateResult {
    pub item_id: String,
    pub index: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportGridLayoutItem {
    pub location_key: String,
    pub asset_id: String,
    pub layout_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportGridSnapshot {
    pub target_height: f64,
    pub total: usize,
    pub items: Vec<ViewportGridLayoutItem>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ViewportFocusInspectMode {
    Fit,
    Fill,
    Actual,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportFocusInspectPayload {
    pub mode: ViewportFocusInspectMode,
    /// Viewport CSS pixel to keep fixed when switching to 100 % (double-click inspect).
    #[serde(default)]
    pub anchor: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportColorReadout {
    pub item_id: String,
    pub hex: String,
    pub rgb: String,
    pub opacity_percent: u8,
    pub x: u32,
    pub y: u32,
    pub sample_width: u32,
    pub sample_height: u32,
    pub source_complete: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportKeepViewPayload {
    pub keep_view: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCompareLinkPayload {
    pub linked: bool,
}

/// Ajuster policy: CSS margin kept around the photo and whether small photos may be enlarged.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportFocusFitPolicyPayload {
    pub margin_css: f32,
    pub upscale_small: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportPageWindow {
    pub offset: usize,
    pub limit: usize,
    pub total: usize,
    pub scene_revision: u64,
    pub virtualized: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportPickPayload {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportPickResult {
    pub item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportRevealPayload {
    pub item_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportVisibilitySnapshot {
    pub visible_item_ids: Vec<String>,
    pub overscan_item_ids: Vec<String>,
    pub scene_revision: u64,
    pub viewport_css_width: f32,
    pub viewport_css_height: f32,
    pub dpi_scale: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportDisplayedPreviewSnapshot {
    pub item_id: Option<String>,
    pub asset_id: Option<String>,
    pub label: Option<String>,
    pub source_width: Option<u32>,
    pub source_height: Option<u32>,
    pub resident_width: Option<u32>,
    pub resident_height: Option<u32>,
    pub resident_lod: Option<u16>,
    pub storage: String,
    pub upload_lod: Option<u16>,
    pub upload_percent: Option<u8>,
    pub pending_uploads: u32,
    pub deferred_uploads: u32,
    pub screen_css_width: Option<f32>,
    pub screen_css_height: Option<f32>,
    pub dpi_scale: f32,
    /// Displayed scale of the Focus photo: 100 = one source pixel per physical pixel
    /// (per CSS pixel for vector sources). `None` outside Focus or before the source is known.
    #[serde(default)]
    pub zoom_percent: Option<f32>,
    /// The Focus photo is on screen larger than its texture, and that texture does not
    /// cover the displayed source. Magnifying a complete texture stays false.
    #[serde(default)]
    pub preview_limited: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportAccessibilityNode {
    pub item_id: String,
    pub label: String,
    pub selected: bool,
    pub focused: bool,
    pub position_in_set: usize,
    pub set_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportAccessibilitySnapshot {
    pub nodes: Vec<ViewportAccessibilityNode>,
    pub scene_revision: u64,
    pub total_assets: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssuePayload {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanFolderResult {
    pub scan_id: String,
    pub root_id: String,
    pub root_path: String,
    pub discovered_count: usize,
    pub skipped_count: usize,
    pub issue_count: usize,
    pub removed_location_count: usize,
    pub recovered_from_scan_id: Option<String>,
    pub issues: Vec<ScanIssuePayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressPayload {
    pub scan_id: String,
    pub root_id: String,
    pub processed_count: usize,
    pub total_count: usize,
    pub discovered_count: usize,
    pub skipped_count: usize,
    pub issue_count: usize,
    pub committed_count: usize,
    pub recovered_from_scan_id: Option<String>,
    pub completed: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedCropPayload {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseAssetPayload {
    pub asset_id: String,
    pub location_key: String,
    pub layout_index: usize,
    pub root_id: String,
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
    pub crop: Option<NormalizedCropPayload>,
    pub preview_cache_path: Option<String>,
    pub canvas_rect: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePagePayload {
    pub root_id: String,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<BrowseAssetPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReopenedLibraryPayload {
    pub root_id: String,
    pub root_path: String,
    pub offset: usize,
    pub total: usize,
    pub assets: Vec<BrowseAssetPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentLibrarySummaryPayload {
    pub root_id: String,
    pub root_path: String,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceScanDepthPayload {
    Direct,
    Recursive,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanSettingsPayload {
    pub root_id: String,
    pub depth: SourceScanDepthPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanGrantPayload {
    pub root_id: String,
    pub depth: SourceScanDepthPayload,
    pub folder_grant_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanRequestPayload {
    pub root_id: String,
    pub scan_id: String,
    #[serde(rename = "folderGrantId")]
    pub grant: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanResultPayload {
    pub generation_id: String,
    pub result: ScanFolderResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanStatePayload {
    pub root_id: Option<String>,
    pub scan_id: String,
    pub generation_id: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanCancellationPayload {
    pub root_id: String,
    pub requests: Vec<SourceScanStatePayload>,
    pub discarded_grant_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChosenSourcePayload {
    pub root_id: String,
    pub name: String,
    pub position: usize,
    pub chosen_at_ms: i64,
    pub depth: SourceScanDepthPayload,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceFolderBatchPayload {
    pub batch_grant_id: String,
    pub source_ids: Vec<String>,
    pub chosen_sources: Vec<ChosenSourcePayload>,
    pub scan_grants: Vec<SourceScanGrantPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceRemovalPayload {
    pub root_id: String,
    pub removed: bool,
    pub watch_stopped: bool,
    pub cancelled_scan_count: usize,
    pub discarded_grant_count: usize,
    pub chosen_sources: Vec<ChosenSourcePayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryPayload {
    pub query_id: String,
    pub revision: u64,
    pub source_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryItemPayload {
    pub item_id: String,
    pub asset: BrowseAssetPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryPagePayload {
    pub query_id: String,
    pub revision: u64,
    pub offset: usize,
    pub total: usize,
    pub catalog_total: usize,
    pub items: Vec<SourceQueryItemPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryPageRequestPayload {
    pub query_id: String,
    pub expected_revision: u64,
    pub filter: BrowseClassificationFilterPayload,
    pub sort: BrowseSortPayload,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQuerySearchRequestPayload {
    pub query_id: String,
    pub expected_revision: u64,
    pub query: String,
    pub filter: BrowseClassificationFilterPayload,
    pub sort: BrowseSortPayload,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQuerySelectionRequestPayload {
    pub query_id: String,
    pub expected_revision: u64,
    pub filter: BrowseClassificationFilterPayload,
    pub sort: BrowseSortPayload,
    pub selected_item_ids: Vec<String>,
    pub active_item_id: Option<String>,
    pub selection_anchor_item_id: Option<String>,
    pub fallback_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQuerySelectionPayload {
    pub query_id: String,
    pub revision: u64,
    pub total: usize,
    pub selected_item_ids: Vec<String>,
    pub active_item_id: Option<String>,
    pub active_index: Option<usize>,
    pub selection_anchor_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQuerySearchPagePayload {
    pub query_id: String,
    pub revision: u64,
    pub query: String,
    pub offset: usize,
    pub total: usize,
    pub context_total: usize,
    pub catalog_total: usize,
    pub items: Vec<SourceQueryItemPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryItemsRequestPayload {
    pub query_id: String,
    pub expected_revision: u64,
    pub filter: BrowseClassificationFilterPayload,
    pub sort: BrowseSortPayload,
    pub item_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceQueryItemsPayload {
    pub query_id: String,
    pub revision: u64,
    pub items: Vec<SourceQueryItemPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualCollectionSummaryPayload {
    pub collection_id: String,
    pub name: String,
    pub asset_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CollectionMembershipMutationPayload {
    pub collection_id: String,
    pub changed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseClassificationFilterPayload {
    pub minimum_rating: Option<u8>,
    pub favorite_only: bool,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortFieldPayload {
    #[default]
    Name,
    Modified,
    Captured,
    Size,
    Rating,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSortDirectionPayload {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseSortPayload {
    pub field: BrowseSortFieldPayload,
    pub direction: BrowseSortDirectionPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowseLocationsPagePayload {
    pub root_id: String,
    pub total: usize,
    pub assets: Vec<BrowseAssetPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchBrowsePagePayload {
    pub root_id: String,
    pub query: String,
    pub offset: usize,
    pub total: usize,
    pub context_total: usize,
    pub assets: Vec<BrowseAssetPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetClassificationPayload {
    pub asset_id: String,
    pub rating: u8,
    pub favorite: bool,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetClassificationBatchPayload {
    pub assets: Vec<AssetClassificationPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetNotePayload {
    pub asset_id: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RotationDirection {
    Clockwise,
    Counterclockwise,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetRotationPayload {
    pub asset_id: String,
    pub direction: RotationDirection,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetRotationBatchPayload {
    pub asset_ids: Vec<String>,
    pub direction: RotationDirection,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetGeometryPayload {
    pub asset_id: String,
    pub quarter_turns: u8,
    pub straighten_degrees: f64,
    pub geometry_revision: u64,
    pub crop: Option<NormalizedCropPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetCropPayload {
    pub asset_id: String,
    pub aspect_ratio: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetGeometryUpdatePayload {
    pub asset_id: String,
    pub crop: Option<NormalizedCropPayload>,
    pub straighten_degrees: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasPositionUpdatePayload {
    pub root_id: String,
    pub location_key: String,
    pub rect: [f64; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasPositionEntryPayload {
    pub location_key: String,
    pub rect: [f64; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasPositionBatchUpdatePayload {
    pub root_id: String,
    pub positions: Vec<CanvasPositionEntryPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportInputBatch {
    pub events: Vec<viewport_engine::ViewportInputEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportReplayResult {
    pub applied_events: usize,
    pub world_center: [f64; 2],
    pub log2_zoom: f64,
    pub animating: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCropUpdate {
    pub asset_id: String,
    pub crop: NormalizedCropPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCanvasPositionUpdate {
    pub item_id: String,
    pub rect: [f64; 4],
    #[serde(default)]
    pub previous_rect: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCanvasPositionCommit {
    pub anchor_item_id: String,
    pub positions: Vec<ViewportCanvasPositionUpdate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCanvasSelectionCommit {
    pub item_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportInputResult {
    pub applied_events: usize,
    pub world_center: [f64; 2],
    pub log2_zoom: f64,
    pub animating: bool,
    pub crop_update: Option<ViewportCropUpdate>,
    pub canvas_position_commit: Option<ViewportCanvasPositionCommit>,
    pub canvas_selection_commit: Option<ViewportCanvasSelectionCommit>,
    pub canvas_marquee: Option<[f32; 4]>,
    pub viewport: ViewportSyncResult,
}

#[cfg(test)]
mod tests {
    use viewport_engine::LayoutMode;

    use super::{PhotoBackground, ThemeMode, photo_background_clear_srgb};

    #[test]
    fn photo_black_clear_stays_off_the_grid() {
        assert_eq!(
            photo_background_clear_srgb(ThemeMode::Dark, PhotoBackground::Black, LayoutMode::Focus),
            [0, 0, 0]
        );
        assert_eq!(
            photo_background_clear_srgb(ThemeMode::Light, PhotoBackground::Black, LayoutMode::Compare),
            [0, 0, 0]
        );
        assert_eq!(
            photo_background_clear_srgb(ThemeMode::Dark, PhotoBackground::Black, LayoutMode::Grid),
            [17, 17, 16]
        );
        assert!(PhotoBackground::Checker.draws_checker(LayoutMode::Focus));
        assert!(!PhotoBackground::Checker.draws_checker(LayoutMode::Grid));
    }
}
