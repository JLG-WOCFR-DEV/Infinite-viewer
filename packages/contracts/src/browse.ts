import { Schema } from 'effect';

export const AssetLabelSchema = Schema.Literal('yellow', 'red', 'blue', 'green');
export type AssetLabel = typeof AssetLabelSchema.Type;

export const NormalizedCropSchema = Schema.Struct({
  x: Schema.Number.pipe(Schema.between(0, 1)),
  y: Schema.Number.pipe(Schema.between(0, 1)),
  width: Schema.Number.pipe(Schema.positive(), Schema.between(0, 1)),
  height: Schema.Number.pipe(Schema.positive(), Schema.between(0, 1)),
});
export type NormalizedCrop = typeof NormalizedCropSchema.Type;

export const CanvasRectSchema = Schema.Tuple(
  Schema.Number,
  Schema.Number,
  Schema.Number.pipe(Schema.positive()),
  Schema.Number.pipe(Schema.positive()),
);
export type CanvasRect = typeof CanvasRectSchema.Type;

export const BrowseAssetSchema = Schema.Struct({
  assetId: Schema.String,
  locationKey: Schema.UUID,
  layoutIndex: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  rootId: Schema.String,
  relativePath: Schema.String,
  fileName: Schema.String,
  mediaType: Schema.String,
  width: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  height: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  rating: Schema.Number.pipe(Schema.int(), Schema.between(0, 5)),
  favorite: Schema.Boolean,
  label: Schema.NullOr(AssetLabelSchema),
  missing: Schema.Boolean,
  geometryRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  quarterTurns: Schema.Number.pipe(Schema.int(), Schema.between(0, 3)),
  straightenDegrees: Schema.Number.pipe(Schema.between(-45, 45)),
  crop: Schema.NullOr(NormalizedCropSchema),
  previewCachePath: Schema.NullOr(Schema.String),
  canvasRect: Schema.optionalWith(Schema.NullOr(CanvasRectSchema), { default: () => null }),
});
export type BrowseAsset = typeof BrowseAssetSchema.Type;

export const BrowsePageSchema = Schema.Struct({
  rootId: Schema.String,
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
});
export type BrowsePage = typeof BrowsePageSchema.Type;

export const ReopenedLibrarySchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
});
export type ReopenedLibrary = typeof ReopenedLibrarySchema.Type;

export const RecentLibrarySummarySchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type RecentLibrarySummary = typeof RecentLibrarySummarySchema.Type;

export const RecentLibrarySummariesSchema = Schema.Array(RecentLibrarySummarySchema);

export const ManualCollectionSummarySchema = Schema.Struct({
  collectionId: Schema.UUID,
  name: Schema.String.pipe(Schema.minLength(1), Schema.maxLength(80)),
  assetCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ManualCollectionSummary = typeof ManualCollectionSummarySchema.Type;

export const ManualCollectionSummariesSchema = Schema.Array(ManualCollectionSummarySchema);

export const CollectionMembershipMutationSchema = Schema.Struct({
  collectionId: Schema.UUID,
  changedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type CollectionMembershipMutation = typeof CollectionMembershipMutationSchema.Type;

export const BrowseClassificationFilterSchema = Schema.Struct({
  minimumRating: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.between(1, 5))),
  favoriteOnly: Schema.Boolean,
  label: Schema.NullOr(AssetLabelSchema),
});
export type BrowseClassificationFilter = typeof BrowseClassificationFilterSchema.Type;

export const EMPTY_BROWSE_CLASSIFICATION_FILTER: BrowseClassificationFilter = {
  minimumRating: null,
  favoriteOnly: false,
  label: null,
};

export const BrowseSortFieldSchema = Schema.Literal('name', 'modified', 'captured', 'size', 'rating');
export type BrowseSortField = typeof BrowseSortFieldSchema.Type;

export const BrowseSortDirectionSchema = Schema.Literal('asc', 'desc');
export type BrowseSortDirection = typeof BrowseSortDirectionSchema.Type;

export const BrowseSortSchema = Schema.Struct({
  field: BrowseSortFieldSchema,
  direction: BrowseSortDirectionSchema,
});
export type BrowseSort = typeof BrowseSortSchema.Type;

export const DEFAULT_BROWSE_SORT: BrowseSort = {
  field: 'name',
  direction: 'asc',
};

export function browseSortIsDefault(sort: BrowseSort): boolean {
  return sort.field === DEFAULT_BROWSE_SORT.field && sort.direction === DEFAULT_BROWSE_SORT.direction;
}

export const BrowseFolderSchema = Schema.Struct({
  prefix: Schema.String.pipe(Schema.minLength(1), Schema.maxLength(240)),
  name: Schema.String.pipe(Schema.minLength(1), Schema.maxLength(240)),
  depth: Schema.Number.pipe(Schema.int(), Schema.between(0, 5)),
  assetCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type BrowseFolder = typeof BrowseFolderSchema.Type;

export const BrowseFoldersSchema = Schema.Array(BrowseFolderSchema);

export const BrowseLocationsPageSchema = Schema.Struct({
  rootId: Schema.String,
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
});
export type BrowseLocationsPage = typeof BrowseLocationsPageSchema.Type;

export const SearchBrowsePageSchema = Schema.Struct({
  rootId: Schema.String,
  query: Schema.String,
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  contextTotal: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
});
export type SearchBrowsePage = typeof SearchBrowsePageSchema.Type;

export const ScanIssueSchema = Schema.Struct({
  path: Schema.String,
  message: Schema.String,
});
export type ScanIssue = typeof ScanIssueSchema.Type;

export const ScanFolderResultSchema = Schema.Struct({
  scanId: Schema.UUID,
  rootId: Schema.String,
  rootPath: Schema.String,
  discoveredCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  skippedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  issueCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  removedLocationCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  recoveredFromScanId: Schema.NullOr(Schema.UUID),
  issues: Schema.Array(ScanIssueSchema),
});
export type ScanFolderResult = typeof ScanFolderResultSchema.Type;

export const ScanProgressSchema = Schema.Struct({
  scanId: Schema.UUID,
  rootId: Schema.String,
  processedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  totalCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  discoveredCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  skippedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  issueCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  committedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  recoveredFromScanId: Schema.NullOr(Schema.UUID),
  completed: Schema.Boolean,
});
export type ScanProgress = typeof ScanProgressSchema.Type;

export const AssetClassificationSchema = Schema.Struct({
  assetId: Schema.String,
  rating: Schema.Number.pipe(Schema.int(), Schema.between(0, 5)),
  favorite: Schema.Boolean,
  label: Schema.NullOr(AssetLabelSchema),
});
export type AssetClassification = typeof AssetClassificationSchema.Type;

export const AssetClassificationBatchSchema = Schema.Struct({
  assets: Schema.Array(AssetClassificationSchema),
});
export type AssetClassificationBatch = typeof AssetClassificationBatchSchema.Type;

export const AssetNoteSchema = Schema.Struct({
  assetId: Schema.String,
  note: Schema.NullOr(Schema.String.pipe(Schema.maxLength(8_192))),
});
export type AssetNote = typeof AssetNoteSchema.Type;

export const RotationDirectionSchema = Schema.Literal('clockwise', 'counterclockwise');
export type RotationDirection = typeof RotationDirectionSchema.Type;

export const AssetRotationSchema = Schema.Struct({
  assetId: Schema.String,
  direction: RotationDirectionSchema,
});
export type AssetRotation = typeof AssetRotationSchema.Type;

export const AssetRotationBatchSchema = Schema.Struct({
  assetIds: Schema.Array(Schema.String),
  direction: RotationDirectionSchema,
});
export type AssetRotationBatch = typeof AssetRotationBatchSchema.Type;

export const AssetGeometrySchema = Schema.Struct({
  assetId: Schema.String,
  quarterTurns: Schema.Number.pipe(Schema.int(), Schema.between(0, 3)),
  straightenDegrees: Schema.Number.pipe(Schema.between(-45, 45)),
  geometryRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  crop: Schema.NullOr(NormalizedCropSchema),
});
export type AssetGeometry = typeof AssetGeometrySchema.Type;

export const AssetCropSchema = Schema.Struct({
  assetId: Schema.String,
  aspectRatio: Schema.NullOr(Schema.Number.pipe(Schema.positive())),
});
export type AssetCrop = typeof AssetCropSchema.Type;

export const AssetGeometryUpdateSchema = Schema.Struct({
  assetId: Schema.String,
  crop: Schema.NullOr(NormalizedCropSchema),
  straightenDegrees: Schema.Number.pipe(Schema.between(-45, 45)),
});
export type AssetGeometryUpdate = typeof AssetGeometryUpdateSchema.Type;

export const CanvasPositionUpdateSchema = Schema.Struct({
  rootId: Schema.String,
  locationKey: Schema.UUID,
  rect: CanvasRectSchema,
});
export type CanvasPositionUpdate = typeof CanvasPositionUpdateSchema.Type;

export const CanvasPositionEntrySchema = Schema.Struct({
  locationKey: Schema.UUID,
  rect: CanvasRectSchema,
});
export type CanvasPositionEntry = typeof CanvasPositionEntrySchema.Type;

export const CanvasPositionBatchUpdateSchema = Schema.Struct({
  rootId: Schema.String,
  positions: Schema.Array(CanvasPositionEntrySchema),
});
export type CanvasPositionBatchUpdate = typeof CanvasPositionBatchUpdateSchema.Type;

export const LIBRARY_COMMANDS = {
  chooseFolder: 'library_choose_folder',
  chooseFolders: 'library_choose_folders',
  consumeSourceIntake: 'library_consume_source_intake',
  captureSourceIntent: 'library_capture_source_intent',
  prepareSourceFolders: 'library_prepare_source_folders',
  discardFolderGrant: 'library_discard_folder_grant',
  listRecentLibraries: 'library_list_recent_libraries',
  openLibrary: 'library_open_library',
  openLastLibrary: 'library_open_last_library',
  openSampleLibrary: 'library_open_sample_library',
  scanFolder: 'library_scan_folder',
  scanSource: 'library_scan_source',
  sourceScanSnapshot: 'library_source_scan_snapshot',
  cancelSourceScan: 'library_cancel_source_scan',
  readSourceScanSettings: 'library_read_source_scan_settings',
  setSourceScanDepth: 'library_set_source_scan_depth',
  listChosenSources: 'library_list_chosen_sources',
  removeChosenSource: 'library_remove_chosen_source',
  chooseCatalogSources: 'library_choose_catalog_sources',
  createSourceQuery: 'library_create_source_query',
  readSourceQuery: 'library_read_source_query',
  setSourceQueryMembers: 'library_set_source_query_members',
  browseSourceQuery: 'library_browse_source_query',
  searchSourceQuery: 'library_search_source_query',
  reconcileSourceQuerySelection: 'library_reconcile_source_query_selection',
  readSourceQueryItems: 'library_read_source_query_items',
  cancelScan: 'library_cancel_scan',
  waitScanIdle: 'library_wait_scan_idle',
  browsePage: 'library_browse_page',
  browseFilteredPage: 'library_browse_filtered_page',
  browseCollectionPage: 'library_browse_collection_page',
  listBrowseFolders: 'library_list_browse_folders',
  browseLocations: 'library_browse_locations',
  listCollections: 'library_list_collections',
  createCollection: 'library_create_collection',
  deleteCollection: 'library_delete_collection',
  addToCollection: 'library_add_to_collection',
  removeFromCollection: 'library_remove_from_collection',
  searchAssets: 'library_search_assets',
  updateClassification: 'library_update_classification',
  updateClassifications: 'library_update_classifications',
  setAssetNote: 'library_set_asset_note',
  readAssetNote: 'library_read_asset_note',
  rotateAsset: 'library_rotate_asset',
  rotateAssets: 'library_rotate_assets',
  setCrop: 'library_set_crop',
  setGeometry: 'library_set_geometry',
  setCanvasPosition: 'library_set_canvas_position',
  setCanvasPositions: 'library_set_canvas_positions',
} as const;

export const LIBRARY_EVENTS = {
  folderGranted: 'library://folder-granted',
  folderRejected: 'library://folder-rejected',
  sourceIntakeAvailable: 'library://source-intake-available',
  dropHover: 'library://drop-hover',
  watchRescanned: 'library://watch-rescanned',
} as const;

export const LibraryWatchRescanSchema = Schema.Struct({
  rootId: Schema.String,
  watchId: Schema.String,
  snapshotRevision: Schema.Number.pipe(Schema.int(), Schema.positive()),
  changedPathCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  overflowRescan: Schema.Boolean,
  discoveredCount: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  catalogTotal: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  removedLocationCount: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  error: Schema.NullOr(Schema.String),
});
export type LibraryWatchRescan = typeof LibraryWatchRescanSchema.Type;
