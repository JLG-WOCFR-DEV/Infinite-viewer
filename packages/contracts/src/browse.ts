import { Effect, Schema } from 'effect';

import { UuidSchema } from './uuid';

export const AssetLabelSchema = Schema.Literals(['yellow', 'red', 'blue', 'green']);
export type AssetLabel = typeof AssetLabelSchema.Type;

export const NormalizedCropSchema = Schema.Struct({
  x: Schema.Number.check(Schema.isBetween({ minimum: 0, maximum: 1 })),
  y: Schema.Number.check(Schema.isBetween({ minimum: 0, maximum: 1 })),
  width: Schema.Number.check(Schema.isGreaterThan(0), Schema.isBetween({ minimum: 0, maximum: 1 })),
  height: Schema.Number.check(Schema.isGreaterThan(0), Schema.isBetween({ minimum: 0, maximum: 1 })),
});
export type NormalizedCrop = typeof NormalizedCropSchema.Type;

export const CanvasRectSchema = Schema.Tuple([
  Schema.Number,
  Schema.Number,
  Schema.Number.check(Schema.isGreaterThan(0)),
  Schema.Number.check(Schema.isGreaterThan(0)),
]);
export type CanvasRect = typeof CanvasRectSchema.Type;

export const BrowseAssetSchema = Schema.Struct({
  assetId: Schema.String,
  locationKey: UuidSchema,
  layoutIndex: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  rootId: Schema.String,
  relativePath: Schema.String,
  fileName: Schema.String,
  mediaType: Schema.String,
  width: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0))),
  height: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0))),
  rating: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 5 })),
  favorite: Schema.Boolean,
  label: Schema.NullOr(AssetLabelSchema),
  missing: Schema.Boolean,
  geometryRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  quarterTurns: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 3 })),
  straightenDegrees: Schema.Number.check(Schema.isBetween({ minimum: -45, maximum: 45 })),
  crop: Schema.NullOr(NormalizedCropSchema),
  previewCachePath: Schema.NullOr(Schema.String),
  canvasRect: Schema.NullOr(CanvasRectSchema).pipe(Schema.withDecodingDefault(Effect.succeed(null))),
});
export type BrowseAsset = typeof BrowseAssetSchema.Type;

export const BrowsePageSchema = Schema.Struct({
  rootId: Schema.String,
  offset: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  assets: Schema.Array(BrowseAssetSchema),
});
export type BrowsePage = typeof BrowsePageSchema.Type;

export const ReopenedLibrarySchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  offset: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  assets: Schema.Array(BrowseAssetSchema),
});
export type ReopenedLibrary = typeof ReopenedLibrarySchema.Type;

export const RecentLibrarySummarySchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type RecentLibrarySummary = typeof RecentLibrarySummarySchema.Type;

export const RecentLibrarySummariesSchema = Schema.Array(RecentLibrarySummarySchema);

export const ManualCollectionSummarySchema = Schema.Struct({
  collectionId: UuidSchema,
  name: Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(80)),
  assetCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type ManualCollectionSummary = typeof ManualCollectionSummarySchema.Type;

export const ManualCollectionSummariesSchema = Schema.Array(ManualCollectionSummarySchema);

export const CollectionMembershipMutationSchema = Schema.Struct({
  collectionId: UuidSchema,
  changedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type CollectionMembershipMutation = typeof CollectionMembershipMutationSchema.Type;

export const BrowseClassificationFilterSchema = Schema.Struct({
  minimumRating: Schema.NullOr(
    Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 5 })),
  ),
  favoriteOnly: Schema.Boolean,
  label: Schema.NullOr(AssetLabelSchema),
});
export type BrowseClassificationFilter = typeof BrowseClassificationFilterSchema.Type;

export const EMPTY_BROWSE_CLASSIFICATION_FILTER: BrowseClassificationFilter = {
  minimumRating: null,
  favoriteOnly: false,
  label: null,
};

export const BrowseLocationsPageSchema = Schema.Struct({
  rootId: Schema.String,
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  assets: Schema.Array(BrowseAssetSchema),
});
export type BrowseLocationsPage = typeof BrowseLocationsPageSchema.Type;

export const SearchBrowsePageSchema = Schema.Struct({
  rootId: Schema.String,
  query: Schema.String,
  offset: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  assets: Schema.Array(BrowseAssetSchema),
});
export type SearchBrowsePage = typeof SearchBrowsePageSchema.Type;

export const ScanIssueSchema = Schema.Struct({
  path: Schema.String,
  message: Schema.String,
});
export type ScanIssue = typeof ScanIssueSchema.Type;

export const ScanFolderResultSchema = Schema.Struct({
  scanId: UuidSchema,
  rootId: Schema.String,
  rootPath: Schema.String,
  discoveredCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  skippedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  issueCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  removedLocationCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  recoveredFromScanId: Schema.NullOr(UuidSchema),
  issues: Schema.Array(ScanIssueSchema),
});
export type ScanFolderResult = typeof ScanFolderResultSchema.Type;

export const ScanProgressSchema = Schema.Struct({
  scanId: UuidSchema,
  rootId: Schema.String,
  processedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  totalCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  discoveredCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  skippedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  issueCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  committedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  recoveredFromScanId: Schema.NullOr(UuidSchema),
  completed: Schema.Boolean,
});
export type ScanProgress = typeof ScanProgressSchema.Type;

export const AssetClassificationSchema = Schema.Struct({
  assetId: Schema.String,
  rating: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 5 })),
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
  note: Schema.NullOr(Schema.String.check(Schema.isMaxLength(8_192))),
});
export type AssetNote = typeof AssetNoteSchema.Type;

export const RotationDirectionSchema = Schema.Literals(['clockwise', 'counterclockwise']);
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
  quarterTurns: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 3 })),
  straightenDegrees: Schema.Number.check(Schema.isBetween({ minimum: -45, maximum: 45 })),
  geometryRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  crop: Schema.NullOr(NormalizedCropSchema),
});
export type AssetGeometry = typeof AssetGeometrySchema.Type;

export const AssetCropSchema = Schema.Struct({
  assetId: Schema.String,
  aspectRatio: Schema.NullOr(Schema.Number.check(Schema.isGreaterThan(0))),
});
export type AssetCrop = typeof AssetCropSchema.Type;

export const AssetGeometryUpdateSchema = Schema.Struct({
  assetId: Schema.String,
  crop: Schema.NullOr(NormalizedCropSchema),
  straightenDegrees: Schema.Number.check(Schema.isBetween({ minimum: -45, maximum: 45 })),
});
export type AssetGeometryUpdate = typeof AssetGeometryUpdateSchema.Type;

export const CanvasPositionUpdateSchema = Schema.Struct({
  rootId: Schema.String,
  locationKey: UuidSchema,
  rect: CanvasRectSchema,
});
export type CanvasPositionUpdate = typeof CanvasPositionUpdateSchema.Type;

export const CanvasPositionEntrySchema = Schema.Struct({
  locationKey: UuidSchema,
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
  listRecentLibraries: 'library_list_recent_libraries',
  openLibrary: 'library_open_library',
  openLastLibrary: 'library_open_last_library',
  openSampleLibrary: 'library_open_sample_library',
  scanFolder: 'library_scan_folder',
  cancelScan: 'library_cancel_scan',
  waitScanIdle: 'library_wait_scan_idle',
  browsePage: 'library_browse_page',
  browseFilteredPage: 'library_browse_filtered_page',
  browseCollectionPage: 'library_browse_collection_page',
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
  dropHover: 'library://drop-hover',
  watchRescanned: 'library://watch-rescanned',
} as const;

export const LibraryWatchRescanSchema = Schema.Struct({
  rootId: Schema.String,
  watchId: Schema.String,
  snapshotRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  changedPathCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  overflowRescan: Schema.Boolean,
  discoveredCount: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0))),
  removedLocationCount: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0))),
  error: Schema.NullOr(Schema.String),
});
export type LibraryWatchRescan = typeof LibraryWatchRescanSchema.Type;
