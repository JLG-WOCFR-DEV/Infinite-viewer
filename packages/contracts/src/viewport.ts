import { Schema } from 'effect';

import { UuidSchema } from './uuid';

import { CanvasRectSchema, NormalizedCropSchema } from './browse';

export const LayoutModeSchema = Schema.Literals(['grid', 'canvas', 'compare', 'focus']);
export type LayoutMode = typeof LayoutModeSchema.Type;

export const ThemeModeSchema = Schema.Literals(['dark', 'light']);
export type ThemeMode = typeof ThemeModeSchema.Type;

export const QualityModeSchema = Schema.Literals(['standard', 'eco']);
export type QualityMode = typeof QualityModeSchema.Type;

export const VIEWPORT_EVENTS = {
  resume: 'viewport://resume',
} as const;

export const ViewportRectSchema = Schema.Struct({
  x: Schema.Number,
  y: Schema.Number,
  width: Schema.Number.check(Schema.isGreaterThan(0)),
  height: Schema.Number.check(Schema.isGreaterThan(0)),
});
export type ViewportRect = typeof ViewportRectSchema.Type;

export const ViewportSyncPayloadSchema = Schema.Struct({
  windowWidth: Schema.Number.check(Schema.isGreaterThan(0)),
  windowHeight: Schema.Number.check(Schema.isGreaterThan(0)),
  viewport: ViewportRectSchema,
  dpiScale: Schema.Number.check(Schema.isGreaterThan(0)),
  layoutMode: LayoutModeSchema,
  theme: ThemeModeSchema,
  instanceCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  reducedMotion: Schema.optional(Schema.Boolean),
  qualityMode: Schema.optional(QualityModeSchema),
});
export type ViewportSyncPayload = typeof ViewportSyncPayloadSchema.Type;

export const ViewportSceneAssetSchema = Schema.Struct({
  itemId: UuidSchema,
  assetId: Schema.String,
  layoutIndex: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  aspectRatio: Schema.Number.check(Schema.isGreaterThan(0)),
  quarterTurns: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 3 })),
  straightenDegrees: Schema.Number.check(Schema.isBetween({ minimum: -45, maximum: 45 })),
  cropRect: Schema.Tuple([Schema.Number, Schema.Number, Schema.Number, Schema.Number]),
  cropEditing: Schema.Boolean,
  cropAspectRatio: Schema.NullOr(Schema.Number.check(Schema.isGreaterThan(0))),
  canvasRect: Schema.NullOr(CanvasRectSchema),
  selected: Schema.Boolean,
  active: Schema.Boolean,
  accessibilityLabel: Schema.String,
});
export type ViewportSceneAsset = typeof ViewportSceneAssetSchema.Type;

export const ViewportScenePayloadSchema = Schema.Struct({
  totalAssets: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  windowOffset: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  windowLimit: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  assets: Schema.Array(ViewportSceneAssetSchema),
});
export type ViewportScenePayload = typeof ViewportScenePayloadSchema.Type;

/** Coordinates are logical viewport pixels, independent of the display scale factor. */
export const ViewportPickPayloadSchema = Schema.Struct({
  x: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  y: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
});
export type ViewportPickPayload = typeof ViewportPickPayloadSchema.Type;

export const ViewportPickResultSchema = Schema.Struct({
  itemId: Schema.NullOr(UuidSchema),
});
export type ViewportPickResult = typeof ViewportPickResultSchema.Type;

export const ViewportRevealPayloadSchema = Schema.Struct({
  itemId: UuidSchema,
  /** Land without a camera flight, e.g. when the action came from the keyboard. */
  instant: Schema.optional(Schema.Boolean),
});
export type ViewportRevealPayload = typeof ViewportRevealPayloadSchema.Type;

export const ViewportCameraResetPayloadSchema = Schema.Struct({
  instant: Schema.optional(Schema.Boolean),
});
export type ViewportCameraResetPayload = typeof ViewportCameraResetPayloadSchema.Type;

export const ViewportPageWindowSchema = Schema.Struct({
  offset: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  limit: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  total: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  sceneRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  virtualized: Schema.Boolean,
});
export type ViewportPageWindow = typeof ViewportPageWindowSchema.Type;

export const ViewportVisibilitySnapshotSchema = Schema.Struct({
  visibleItemIds: Schema.Array(UuidSchema),
  overscanItemIds: Schema.Array(UuidSchema),
  sceneRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type ViewportVisibilitySnapshot = typeof ViewportVisibilitySnapshotSchema.Type;

export const ViewportAccessibilityNodeSchema = Schema.Struct({
  itemId: UuidSchema,
  label: Schema.String,
  selected: Schema.Boolean,
  focused: Schema.Boolean,
  positionInSet: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  setSize: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type ViewportAccessibilityNode = typeof ViewportAccessibilityNodeSchema.Type;

export const ViewportAccessibilitySnapshotSchema = Schema.Struct({
  nodes: Schema.Array(ViewportAccessibilityNodeSchema),
  sceneRevision: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  totalAssets: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
});
export type ViewportAccessibilitySnapshot = typeof ViewportAccessibilitySnapshotSchema.Type;

export const ViewportSyncResultSchema = Schema.Struct({
  ready: Schema.Boolean,
  backend: Schema.String,
  adapter: Schema.String,
  rendererGeneration: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  instanceCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  frameIndex: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  lastFrameCpuMs: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
});
export type ViewportSyncResult = typeof ViewportSyncResultSchema.Type;

export const PreviewIngestResultSchema = Schema.Struct({
  viewport: ViewportSyncResultSchema,
  cachePath: Schema.NullOr(Schema.String),
  cacheWarning: Schema.NullOr(Schema.String),
});
export type PreviewIngestResult = typeof PreviewIngestResultSchema.Type;

/** Pointer, pan and zoom coordinates use logical viewport pixels. */
export const ViewportInputEventSchema = Schema.Union([
  Schema.Struct({ type: Schema.Literal('pointerDown'), x: Schema.Number, y: Schema.Number }),
  Schema.Struct({
    type: Schema.Literal('pointerMove'),
    x: Schema.Number,
    y: Schema.Number,
    dtMs: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  }),
  Schema.Struct({ type: Schema.Literal('pointerUp') }),
  Schema.Struct({ type: Schema.Literal('pointerHover'), x: Schema.Number, y: Schema.Number }),
  Schema.Struct({ type: Schema.Literal('pointerLeave') }),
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
  Schema.Struct({
    type: Schema.Literal('tick'),
    dtMs: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  }),
]);
export type ViewportInputEvent = typeof ViewportInputEventSchema.Type;

export const ViewportInputBatchSchema = Schema.Struct({
  events: Schema.Array(ViewportInputEventSchema),
});
export type ViewportInputBatch = typeof ViewportInputBatchSchema.Type;

export const ViewportReplayResultSchema = Schema.Struct({
  appliedEvents: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  worldCenter: Schema.Tuple([Schema.Number, Schema.Number]),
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
  itemId: UuidSchema,
  rect: CanvasRectSchema,
});
export type ViewportCanvasPositionUpdate = typeof ViewportCanvasPositionUpdateSchema.Type;

export const ViewportCanvasPositionCommitSchema = Schema.Struct({
  anchorItemId: UuidSchema,
  positions: Schema.Array(ViewportCanvasPositionUpdateSchema),
});
export type ViewportCanvasPositionCommit = typeof ViewportCanvasPositionCommitSchema.Type;

export const ViewportInputResultSchema = Schema.Struct({
  appliedEvents: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  worldCenter: Schema.Tuple([Schema.Number, Schema.Number]),
  log2Zoom: Schema.Number,
  animating: Schema.Boolean,
  cropUpdate: Schema.NullOr(ViewportCropUpdateSchema),
  canvasPositionCommit: Schema.NullOr(ViewportCanvasPositionCommitSchema),
  viewport: ViewportSyncResultSchema,
});
export type ViewportInputResult = typeof ViewportInputResultSchema.Type;

export const BenchmarkSnapshotSchema = Schema.Struct({
  frameIndex: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  instanceCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  frameCpuMs: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  frameSampleCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  frameCpuP50Ms: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  frameCpuP95Ms: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  frameCpuP99Ms: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  frameCpuMaxMs: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  uploadBytes: Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
});
export type BenchmarkSnapshot = typeof BenchmarkSnapshotSchema.Type;

export const VIEWPORT_COMMANDS = {
  sync: 'viewport_sync',
  resetCamera: 'viewport_reset_camera',
  replayInput: 'viewport_replay_input',
  applyInput: 'viewport_apply_input',
  benchmarkSnapshot: 'viewport_benchmark_snapshot',
  setScene: 'viewport_set_scene',
  pick: 'viewport_pick',
  revealItem: 'viewport_reveal_item',
  visibilitySnapshot: 'viewport_visibility_snapshot',
  accessibilitySnapshot: 'viewport_accessibility_snapshot',
  pageWindow: 'viewport_page_window',
  ingestPreview: 'viewport_ingest_preview',
  loadCachedPreview: 'viewport_load_cached_preview',
} as const;
