import { Schema } from 'effect';

import { BrowseAssetSchema } from './browse';

export const ViewerContextKindSchema = Schema.Literal('folder', 'sources', 'selection', 'board');
export type ViewerContextKind = typeof ViewerContextKindSchema.Type;

export const ViewerModeSchema = Schema.Literal('photo', 'grid', 'moodboard');
export type ViewerMode = typeof ViewerModeSchema.Type;

export const ViewerLoadingStateSchema = Schema.Literal('enumerating', 'preparing', 'ready', 'error');
export type ViewerLoadingState = typeof ViewerLoadingStateSchema.Type;

export const ViewerSnapshotSchema = Schema.Struct({
  sessionId: Schema.String,
  contentRevision: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  sequence: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  contextKind: ViewerContextKindSchema,
  mode: ViewerModeSchema,
  requestedItemId: Schema.NullOr(Schema.String),
  presentedItemId: Schema.NullOr(Schema.String),
  total: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  index: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  orderReady: Schema.Boolean,
  canPrevious: Schema.Boolean,
  canNext: Schema.Boolean,
  loading: ViewerLoadingStateSchema,
});
export type ViewerSnapshot = typeof ViewerSnapshotSchema.Type;

export const ViewerSessionPageSchema = Schema.Struct({
  publicationRevision: Schema.Number.pipe(Schema.int(), Schema.between(1, Number.MAX_SAFE_INTEGER)),
  snapshot: ViewerSnapshotSchema,
  items: Schema.Array(BrowseAssetSchema),
});
export type ViewerSessionPage = typeof ViewerSessionPageSchema.Type;

export const ViewerSessionRetirementSchema = Schema.Struct({
  publicationRevision: Schema.Number.pipe(Schema.int(), Schema.between(1, Number.MAX_SAFE_INTEGER)),
  retiredSessionId: Schema.NullOr(Schema.UUID),
});
export type ViewerSessionRetirement = typeof ViewerSessionRetirementSchema.Type;

export const VIEWER_COMMANDS = {
  chooseImage: 'viewer_choose_image',
  snapshot: 'viewer_snapshot',
  retire: 'viewer_retire',
  navigate: 'viewer_navigate',
  consumePending: 'viewer_consume_pending',
  setWrap: 'viewer_set_wrap',
} as const;

export const VIEWER_EVENTS = {
  snapshot: 'viewer://snapshot',
  opened: 'viewer://opened',
} as const;
