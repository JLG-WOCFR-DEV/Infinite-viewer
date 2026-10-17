import { Schema } from 'effect';

import {
  BrowseClassificationFilterSchema,
  BrowseSortSchema,
  CanvasRectSchema,
  DEFAULT_BROWSE_SORT,
  NormalizedCropSchema,
} from './browse';

export const LayoutModeSchema = Schema.Literal('grid', 'canvas', 'compare', 'focus');
export type LayoutMode = typeof LayoutModeSchema.Type;

export const ThemeModeSchema = Schema.Literal('dark', 'light');
export type ThemeMode = typeof ThemeModeSchema.Type;

export const PhotoBackgroundSchema = Schema.Literal('theme', 'black', 'checker');
export type PhotoBackground = typeof PhotoBackgroundSchema.Type;

export const ViewportColorReadoutSchema = Schema.Struct({
  itemId: Schema.String,
  hex: Schema.String.pipe(Schema.pattern(/^#[0-9A-F]{6}$/u)),
  rgb: Schema.String,
  opacityPercent: Schema.Number.pipe(Schema.int(), Schema.between(0, 100)),
  x: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  y: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  sampleWidth: Schema.Number.pipe(Schema.int(), Schema.positive()),
  sampleHeight: Schema.Number.pipe(Schema.int(), Schema.positive()),
  sourceComplete: Schema.Boolean,
});
export type ViewportColorReadout = typeof ViewportColorReadoutSchema.Type;

export const VIEWPORT_EVENTS = {
  resume: 'viewport://resume',
  previewCached: 'viewport://preview-cached',
  noteText: 'viewport://note-text',
} as const;

export const NoteTextNoticeSchema = Schema.Struct({
  boardId: Schema.NullOr(Schema.UUID),
  revision: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER))),
  notice: Schema.Literal('clear', 'reduced', 'unavailable'),
});
export type NoteTextNotice = typeof NoteTextNoticeSchema.Type;

export const PreviewCacheNotificationSchema = Schema.Struct({
  assetId: Schema.String,
  locationKey: Schema.String,
  geometryRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  cachePath: Schema.String,
});
export type PreviewCacheNotification = typeof PreviewCacheNotificationSchema.Type;

export const ViewportRectSchema = Schema.Struct({
  x: Schema.Number,
  y: Schema.Number,
  width: Schema.Number.pipe(Schema.positive()),
  height: Schema.Number.pipe(Schema.positive()),
});
export type ViewportRect = typeof ViewportRectSchema.Type;

export const ViewportSyncPayloadSchema = Schema.Struct({
  windowWidth: Schema.Number.pipe(Schema.positive()),
  windowHeight: Schema.Number.pipe(Schema.positive()),
  viewport: ViewportRectSchema,
  dpiScale: Schema.Number.pipe(Schema.positive()),
  layoutMode: LayoutModeSchema,
  theme: ThemeModeSchema,
  photoBackground: Schema.optionalWith(PhotoBackgroundSchema, { default: () => 'theme' }),
  instanceCount: Schema.Number.pipe(Schema.int(), Schema.positive()),
  reducedMotion: Schema.optionalWith(Schema.Boolean, { default: () => false }),
});
export type ViewportSyncPayload = typeof ViewportSyncPayloadSchema.Type;

export const ViewportSceneAssetSchema = Schema.Struct({
  itemId: Schema.UUID,
  assetId: Schema.String,
  resource: Schema.optional(Schema.NullOr(Schema.Struct({ rootId: Schema.UUID, locationKey: Schema.UUID }))),
  layoutIndex: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  aspectRatio: Schema.Number.pipe(Schema.positive()),
  quarterTurns: Schema.Number.pipe(Schema.int(), Schema.between(0, 3)),
  straightenDegrees: Schema.Number.pipe(Schema.between(-45, 45)),
  cropRect: Schema.Tuple(Schema.Number, Schema.Number, Schema.Number, Schema.Number),
  cropEditing: Schema.Boolean,
  cropAspectRatio: Schema.NullOr(Schema.Number.pipe(Schema.positive())),
  canvasRect: Schema.NullOr(CanvasRectSchema),
  canvasRotationDegrees: Schema.optional(Schema.Number.pipe(Schema.between(-360_000, 360_000))),
  selected: Schema.Boolean,
  active: Schema.Boolean,
  accessibilityLabel: Schema.String,
  sourceWidth: Schema.optional(Schema.Number.pipe(Schema.int(), Schema.positive())),
  sourceHeight: Schema.optional(Schema.Number.pipe(Schema.int(), Schema.positive())),
  vector: Schema.optionalWith(Schema.Boolean, { default: () => false }),
});
export type ViewportSceneAsset = typeof ViewportSceneAssetSchema.Type;

export const ViewportCatalogContextSchema = Schema.Struct({
  rootId: Schema.UUID,
  collectionId: Schema.NullOr(Schema.UUID),
  filter: BrowseClassificationFilterSchema,
  sort: Schema.optionalWith(BrowseSortSchema, { default: () => DEFAULT_BROWSE_SORT }),
  folderPrefix: Schema.optionalWith(Schema.NullOr(Schema.String), { default: () => null }),
  revision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ViewportCatalogContext = typeof ViewportCatalogContextSchema.Type;

export const ViewportSourceQueryContextSchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: Schema.Number.pipe(
    Schema.int(),
    Schema.nonNegative(),
    Schema.lessThanOrEqualTo(Number.MAX_SAFE_INTEGER),
  ),
  filter: BrowseClassificationFilterSchema,
  sort: Schema.optionalWith(BrowseSortSchema, { default: () => DEFAULT_BROWSE_SORT }),
});
export type ViewportSourceQueryContext = typeof ViewportSourceQueryContextSchema.Type;

export const ViewportBoardContextSchema = Schema.Struct({
  boardId: Schema.UUID,
  revision: Schema.Number.pipe(
    Schema.int(),
    Schema.nonNegative(),
    Schema.lessThanOrEqualTo(Number.MAX_SAFE_INTEGER),
  ),
});
export type ViewportBoardContext = typeof ViewportBoardContextSchema.Type;

const BoardFitIdsSchema = Schema.Array(Schema.UUID).pipe(
  Schema.maxItems(1024),
  Schema.filter((ids) => new Set(ids).size === ids.length, {
    message: () => 'Fit identities must be unique',
  }),
);
export const ViewportBoardFitTargetSchema = Schema.Union(
  Schema.Struct({ type: Schema.Literal('all') }),
  Schema.Struct({ type: Schema.Literal('selected') }),
  Schema.Struct({ type: Schema.Literal('nodes'), nodeIds: BoardFitIdsSchema }),
  Schema.Struct({ type: Schema.Literal('allExcept'), nodeIds: BoardFitIdsSchema }),
);
export const ViewportBoardSelectionPayloadSchema = Schema.Struct({
  boardContext: ViewportBoardContextSchema,
  action: Schema.Union(
    Schema.Struct({ type: Schema.Literal('read', 'all', 'clear') }),
    Schema.Struct({
      type: Schema.Literal('point'),
      x: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
      y: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
      toggle: Schema.Boolean,
    }),
  ),
});
export const ViewportBoardSelectionResultSchema = Schema.Struct({
  boardId: Schema.UUID,
  revision: Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER)),
  selectedCount: Schema.Number.pipe(Schema.int(), Schema.between(0, 100_000)),
  activeNodeId: Schema.NullOr(Schema.UUID),
});
export type ViewportBoardSelectionPayload = typeof ViewportBoardSelectionPayloadSchema.Type;
export type ViewportBoardSelectionResult = typeof ViewportBoardSelectionResultSchema.Type;
export const ViewportBoardFitPayloadSchema = Schema.Struct({
  boardContext: ViewportBoardContextSchema,
  target: ViewportBoardFitTargetSchema,
});
export type ViewportBoardFitPayload = typeof ViewportBoardFitPayloadSchema.Type;
export const ViewportBoardFitResultSchema = Schema.Struct({ fitted: Schema.Boolean });
export type ViewportBoardFitResult = typeof ViewportBoardFitResultSchema.Type;
export const ViewportBoardOverviewRevealPayloadSchema = Schema.Struct({
  boardContext: ViewportBoardContextSchema,
  x: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
  y: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
});
export type ViewportBoardOverviewRevealPayload = typeof ViewportBoardOverviewRevealPayloadSchema.Type;
export const ViewportBoardOverviewRevealResultSchema = Schema.Struct({
  revealed: Schema.Boolean,
  count: Schema.Number.pipe(Schema.int(), Schema.between(0, 100_000)),
});
export type ViewportBoardOverviewRevealResult = typeof ViewportBoardOverviewRevealResultSchema.Type;

export const ViewportScenePayloadSchema = Schema.Struct({
  catalogContext: Schema.optional(Schema.NullOr(ViewportCatalogContextSchema)),
  sourceQueryContext: Schema.optional(Schema.NullOr(ViewportSourceQueryContextSchema)),
  boardContext: Schema.optional(Schema.NullOr(ViewportBoardContextSchema)),
  totalAssets: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  windowOffset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  windowLimit: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(ViewportSceneAssetSchema),
}).pipe(
  Schema.filter(
    (scene) =>
      [scene.catalogContext, scene.sourceQueryContext, scene.boardContext].filter(Boolean).length <= 1,
    {
      message: () => 'A viewport scene must have one content context',
    },
  ),
  Schema.filter((scene) => !scene.boardContext || scene.assets.length === 0, {
    message: () => 'Document geometry is loaded by the native spatial runtime',
  }),
  Schema.filter(
    (scene) =>
      !scene.sourceQueryContext ||
      scene.assets.every(
        (asset) =>
          Boolean(asset.resource) &&
          Schema.is(Schema.UUID)(asset.itemId) &&
          Schema.is(Schema.UUID)(asset.assetId),
      ),
    { message: () => 'Source-query display items require real catalogue resource identities' },
  ),
);
export type ViewportScenePayload = typeof ViewportScenePayloadSchema.Type;

export const GridDirectionSchema = Schema.Literal(
  'previous',
  'next',
  'up',
  'down',
  'pageUp',
  'pageDown',
  'first',
  'last',
);
export type GridDirection = typeof GridDirectionSchema.Type;

export const ViewportGridDensityPayloadSchema = Schema.Struct({
  targetHeight: Schema.Number.pipe(Schema.positive()),
});
export type ViewportGridDensityPayload = typeof ViewportGridDensityPayloadSchema.Type;

export const ViewportGridNavigatePayloadSchema = Schema.Struct({
  direction: GridDirectionSchema,
  currentItemId: Schema.NullOr(Schema.UUID),
});
export type ViewportGridNavigatePayload = typeof ViewportGridNavigatePayloadSchema.Type;

export const ViewportGridNavigateResultSchema = Schema.Struct({
  itemId: Schema.UUID,
  index: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ViewportGridNavigateResult = typeof ViewportGridNavigateResultSchema.Type;

export const ViewportGridLayoutItemSchema = Schema.Struct({
  locationKey: Schema.UUID,
  assetId: Schema.String,
  layoutIndex: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ViewportGridLayoutItem = typeof ViewportGridLayoutItemSchema.Type;

export const ViewportGridSnapshotSchema = Schema.Struct({
  targetHeight: Schema.Number.pipe(Schema.positive()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  items: Schema.Array(ViewportGridLayoutItemSchema),
});
export type ViewportGridSnapshot = typeof ViewportGridSnapshotSchema.Type;

export const ViewportFocusInspectModeSchema = Schema.Literal('fit', 'fill', 'actual');
export type ViewportFocusInspectMode = typeof ViewportFocusInspectModeSchema.Type;

export const ViewportFocusInspectPayloadSchema = Schema.Struct({
  mode: ViewportFocusInspectModeSchema,
  /** Viewport CSS pixel kept fixed while zooming to 100 % (double-click inspect). */
  anchor: Schema.optional(Schema.Tuple(Schema.Number, Schema.Number)),
});
export type ViewportFocusInspectPayload = typeof ViewportFocusInspectPayloadSchema.Type;

export const ViewportKeepViewPayloadSchema = Schema.Struct({
  keepView: Schema.Boolean,
});
export type ViewportKeepViewPayload = typeof ViewportKeepViewPayloadSchema.Type;

export const ViewportCompareLinkPayloadSchema = Schema.Struct({
  linked: Schema.Boolean,
});
export type ViewportCompareLinkPayload = typeof ViewportCompareLinkPayloadSchema.Type;

/** Ajuster policy: CSS margin around the fitted photo and whether small photos may be enlarged. */
export const ViewportFocusFitPolicyPayloadSchema = Schema.Struct({
  marginCss: Schema.Number.pipe(Schema.finite(), Schema.between(0, 512)),
  upscaleSmall: Schema.Boolean,
});
export type ViewportFocusFitPolicyPayload = typeof ViewportFocusFitPolicyPayloadSchema.Type;

/** CSS margin kept on each side of a fitted photo while the chrome is visible. */
export const FOCUS_FIT_MARGIN_CSS = 16;
/** CSS margin used when the photo is inspected without chrome. */
export const FOCUS_FIT_MARGIN_IMMERSIVE_CSS = 0;

/** Coordinates are logical viewport pixels, independent of the display scale factor. */
export const ViewportPickPayloadSchema = Schema.Struct({
  x: Schema.Number.pipe(Schema.nonNegative()),
  y: Schema.Number.pipe(Schema.nonNegative()),
});
export type ViewportPickPayload = typeof ViewportPickPayloadSchema.Type;

export const ViewportPickResultSchema = Schema.Struct({
  itemId: Schema.NullOr(Schema.UUID),
});
export type ViewportPickResult = typeof ViewportPickResultSchema.Type;

export const ViewportRevealPayloadSchema = Schema.Struct({
  itemId: Schema.UUID,
});
export type ViewportRevealPayload = typeof ViewportRevealPayloadSchema.Type;

export const ViewportPageWindowSchema = Schema.Struct({
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  limit: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  sceneRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  virtualized: Schema.Boolean,
});
export type ViewportPageWindow = typeof ViewportPageWindowSchema.Type;

export const ViewportVisibilitySnapshotSchema = Schema.Struct({
  visibleItemIds: Schema.Array(Schema.UUID),
  overscanItemIds: Schema.Array(Schema.UUID),
  sceneRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  viewportCssWidth: Schema.Number.pipe(Schema.nonNegative()),
  viewportCssHeight: Schema.Number.pipe(Schema.nonNegative()),
  dpiScale: Schema.Number.pipe(Schema.positive()),
});
export type ViewportVisibilitySnapshot = typeof ViewportVisibilitySnapshotSchema.Type;

export const ViewportDisplayedPreviewSnapshotSchema = Schema.Struct({
  itemId: Schema.NullOr(Schema.String),
  assetId: Schema.NullOr(Schema.String),
  label: Schema.NullOr(Schema.String),
  sourceWidth: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  sourceHeight: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  residentWidth: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  residentHeight: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  residentLod: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  storage: Schema.Literal('atlas', 'photoDetail', 'none'),
  uploadLod: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  uploadPercent: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.between(0, 100))),
  pendingUploads: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  deferredUploads: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  screenCssWidth: Schema.NullOr(Schema.Number.pipe(Schema.nonNegative())),
  screenCssHeight: Schema.NullOr(Schema.Number.pipe(Schema.nonNegative())),
  dpiScale: Schema.Number.pipe(Schema.positive()),
  /** Focus photo scale, 100 = one source pixel per physical pixel. Null outside Focus. */
  zoomPercent: Schema.optionalWith(Schema.NullOr(Schema.Number.pipe(Schema.positive())), {
    default: () => null,
  }),
  /** True when the Focus texture is stretched and still smaller than the displayed source. */
  previewLimited: Schema.optionalWith(Schema.Boolean, { default: () => false }),
});
export type ViewportDisplayedPreviewSnapshot = typeof ViewportDisplayedPreviewSnapshotSchema.Type;

export const ViewportAccessibilityNodeSchema = Schema.Struct({
  itemId: Schema.UUID,
  label: Schema.String,
  selected: Schema.Boolean,
  focused: Schema.Boolean,
  positionInSet: Schema.Number.pipe(Schema.int(), Schema.positive()),
  setSize: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ViewportAccessibilityNode = typeof ViewportAccessibilityNodeSchema.Type;

export const ViewportAccessibilitySnapshotSchema = Schema.Struct({
  nodes: Schema.Array(ViewportAccessibilityNodeSchema),
  sceneRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  totalAssets: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type ViewportAccessibilitySnapshot = typeof ViewportAccessibilitySnapshotSchema.Type;

export const ViewportSyncResultSchema = Schema.Struct({
  ready: Schema.Boolean,
  backend: Schema.String,
  adapter: Schema.String,
  rendererGeneration: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  instanceCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  frameIndex: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  lastFrameCpuMs: Schema.Number.pipe(Schema.nonNegative()),
});
export type ViewportSyncResult = typeof ViewportSyncResultSchema.Type;

export const PreviewIngestResultSchema = Schema.Struct({
  viewport: ViewportSyncResultSchema,
  cachePath: Schema.NullOr(Schema.String),
  cacheWarning: Schema.NullOr(Schema.String),
});
export type PreviewIngestResult = typeof PreviewIngestResultSchema.Type;

/** Pointer, pan and zoom coordinates use logical viewport pixels. */
export const ViewportInputEventSchema = Schema.Union(
  Schema.Struct({ type: Schema.Literal('pointerDown'), x: Schema.Number, y: Schema.Number }),
  Schema.Struct({
    type: Schema.Literal('pointerMove'),
    x: Schema.Number,
    y: Schema.Number,
    dtMs: Schema.Number.pipe(Schema.nonNegative()),
  }),
  Schema.Struct({ type: Schema.Literal('pointerUp') }),
  Schema.Struct({
    type: Schema.Literal('scrollPan'),
    deltaX: Schema.Number,
    deltaY: Schema.Number,
  }),
  Schema.Struct({
    type: Schema.Literal('zoom'),
    x: Schema.Number,
    y: Schema.Number,
    deltaLog2: Schema.Number,
  }),
  Schema.Struct({ type: Schema.Literal('tick'), dtMs: Schema.Number.pipe(Schema.nonNegative()) }),
);
export type ViewportInputEvent = typeof ViewportInputEventSchema.Type;

export const ViewportInputBatchSchema = Schema.Struct({
  events: Schema.Array(ViewportInputEventSchema),
});
export type ViewportInputBatch = typeof ViewportInputBatchSchema.Type;

export const ViewportReplayResultSchema = Schema.Struct({
  appliedEvents: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  worldCenter: Schema.Tuple(Schema.Number, Schema.Number),
  log2Zoom: Schema.Number,
  animating: Schema.Boolean,
});
export type ViewportReplayResult = typeof ViewportReplayResultSchema.Type;

export const ViewportCropUpdateSchema = Schema.Struct({
  assetId: Schema.String,
  crop: NormalizedCropSchema,
});
export type ViewportCropUpdate = typeof ViewportCropUpdateSchema.Type;

export const ViewportCanvasPositionUpdateSchema = Schema.Struct({
  itemId: Schema.UUID,
  rect: CanvasRectSchema,
  previousRect: Schema.optional(Schema.NullOr(CanvasRectSchema)),
});
export type ViewportCanvasPositionUpdate = typeof ViewportCanvasPositionUpdateSchema.Type;

export const ViewportCanvasPositionCommitSchema = Schema.Struct({
  anchorItemId: Schema.UUID,
  positions: Schema.Array(ViewportCanvasPositionUpdateSchema),
});
export type ViewportCanvasPositionCommit = typeof ViewportCanvasPositionCommitSchema.Type;

export const ViewportCanvasSelectionCommitSchema = Schema.Struct({
  itemIds: Schema.Array(Schema.UUID),
});
export type ViewportCanvasSelectionCommit = typeof ViewportCanvasSelectionCommitSchema.Type;

export const ViewportInputResultSchema = Schema.Struct({
  appliedEvents: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  worldCenter: Schema.Tuple(Schema.Number, Schema.Number),
  log2Zoom: Schema.Number,
  animating: Schema.Boolean,
  cropUpdate: Schema.NullOr(ViewportCropUpdateSchema),
  canvasPositionCommit: Schema.NullOr(ViewportCanvasPositionCommitSchema),
  canvasSelectionCommit: Schema.NullOr(ViewportCanvasSelectionCommitSchema),
  canvasMarquee: Schema.NullOr(Schema.Tuple(Schema.Number, Schema.Number, Schema.Number, Schema.Number)),
  viewport: ViewportSyncResultSchema,
});
export type ViewportInputResult = typeof ViewportInputResultSchema.Type;

export const BenchmarkSnapshotSchema = Schema.Struct({
  frameIndex: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  instanceCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  frameCpuMs: Schema.Number.pipe(Schema.nonNegative()),
  frameSampleCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  frameCpuP50Ms: Schema.Number.pipe(Schema.nonNegative()),
  frameCpuP95Ms: Schema.Number.pipe(Schema.nonNegative()),
  frameCpuP99Ms: Schema.Number.pipe(Schema.nonNegative()),
  frameCpuMaxMs: Schema.Number.pipe(Schema.nonNegative()),
  uploadBytes: Schema.Number.pipe(Schema.nonNegative()),
});
export type BenchmarkSnapshot = typeof BenchmarkSnapshotSchema.Type;

export const VIEWPORT_COMMANDS = {
  noteTextStatus: 'viewport_board_text_status',
  sync: 'viewport_sync',
  resetCamera: 'viewport_reset_camera',
  replayInput: 'viewport_replay_input',
  applyInput: 'viewport_apply_input',
  benchmarkSnapshot: 'viewport_benchmark_snapshot',
  setScene: 'viewport_set_scene',
  fitBoard: 'viewport_board_fit',
  revealBoardOverview: 'viewport_board_reveal_overview',
  selectBoard: 'viewport_board_select',
  pick: 'viewport_pick',
  revealItem: 'viewport_reveal_item',
  visibilitySnapshot: 'viewport_visibility_snapshot',
  displayedPreview: 'viewport_displayed_preview',
  accessibilitySnapshot: 'viewport_accessibility_snapshot',
  pageWindow: 'viewport_page_window',
  ingestPreview: 'viewport_ingest_preview',
  loadCachedPreview: 'viewport_load_cached_preview',
  setGridDensity: 'viewport_set_grid_density',
  navigateGrid: 'viewport_navigate_grid',
  gridSnapshot: 'viewport_grid_snapshot',
  setFocusInspect: 'viewport_set_focus_inspect',
  setPixelGrid: 'viewport_set_pixel_grid',
  readColor: 'viewport_read_color',
  setKeepView: 'viewport_set_keep_view',
  setCompareLink: 'viewport_set_compare_link',
  setFocusFitPolicy: 'viewport_set_focus_fit_policy',
} as const;

export const PREVIEW_CACHE_COMMANDS = {
  setBudget: 'preview_cache_set_budget',
} as const;

export const PHOTO_COMMANDS = {
  toggleFullscreen: 'photo_toggle_fullscreen',
  revealInFileManager: 'photo_reveal_in_file_manager',
  copyImage: 'photo_copy_image',
  copyName: 'photo_copy_name',
  copyFile: 'photo_copy_file',
  copyPath: 'photo_copy_path',
  moveToTrash: 'photo_move_to_trash',
  undoTrash: 'photo_undo_trash',
  inspectInfo: 'photo_inspect_info',
  openDefault: 'photo_open_default',
  openWith: 'photo_open_with',
} as const;

export const PhotoSelectionPayloadSchema = Schema.Struct({
  assetId: Schema.String,
  locationKey: Schema.UUID,
});
export type PhotoSelectionPayload = typeof PhotoSelectionPayloadSchema.Type;

export const PhotoFullscreenStateSchema = Schema.Struct({
  fullscreen: Schema.Boolean,
});
export type PhotoFullscreenState = typeof PhotoFullscreenStateSchema.Type;

export const PhotoTrashResultSchema = Schema.Struct({
  trashed: Schema.Boolean,
  canUndo: Schema.Boolean,
});
export type PhotoTrashResult = typeof PhotoTrashResultSchema.Type;

export const PhotoUndoTrashResultSchema = Schema.Struct({
  restored: Schema.Boolean,
});
export type PhotoUndoTrashResult = typeof PhotoUndoTrashResultSchema.Type;

const HistogramChannelSchema = Schema.Array(Schema.Number.pipe(Schema.int(), Schema.nonNegative())).pipe(
  Schema.minItems(1),
  Schema.maxItems(256),
);

export const PhotoHistogramSchema = Schema.Struct({
  luma: HistogramChannelSchema,
  red: HistogramChannelSchema,
  green: HistogramChannelSchema,
  blue: HistogramChannelSchema,
});
export type PhotoHistogram = typeof PhotoHistogramSchema.Type;

export const PhotoInspectInfoSchema = Schema.Struct({
  fileSizeBytes: Schema.Number,
  modifiedAtMs: Schema.NullOr(Schema.Number),
  takenAt: Schema.NullOr(Schema.String),
  camera: Schema.NullOr(Schema.String),
  lens: Schema.NullOr(Schema.String),
  focalLength: Schema.NullOr(Schema.String),
  aperture: Schema.NullOr(Schema.String),
  shutter: Schema.NullOr(Schema.String),
  iso: Schema.NullOr(Schema.String),
  colorProfile: Schema.NullOr(Schema.String),
  histogram: Schema.optionalWith(Schema.NullOr(PhotoHistogramSchema), { default: () => null }),
});
export type PhotoInspectInfo = typeof PhotoInspectInfoSchema.Type;
