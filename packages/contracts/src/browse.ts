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

export const LIBRARY_COMMANDS = {
  chooseFolder: 'library_choose_folder',
  openLastLibrary: 'library_open_last_library',
  openSampleLibrary: 'library_open_sample_library',
  scanFolder: 'library_scan_folder',
  cancelScan: 'library_cancel_scan',
  waitScanIdle: 'library_wait_scan_idle',
  browsePage: 'library_browse_page',
  browseFilteredPage: 'library_browse_filtered_page',
  browseLocations: 'library_browse_locations',
  searchAssets: 'library_search_assets',
  updateClassification: 'library_update_classification',
  updateClassifications: 'library_update_classifications',
  setAssetNote: 'library_set_asset_note',
  readAssetNote: 'library_read_asset_note',
  rotateAsset: 'library_rotate_asset',
  rotateAssets: 'library_rotate_assets',
  setCrop: 'library_set_crop',
  setGeometry: 'library_set_geometry',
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
  snapshotRevision: Schema.Number.pipe(Schema.int(), Schema.positive()),
  changedPathCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  overflowRescan: Schema.Boolean,
  discoveredCount: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  removedLocationCount: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  error: Schema.NullOr(Schema.String),
});
export type LibraryWatchRescan = typeof LibraryWatchRescanSchema.Type;
