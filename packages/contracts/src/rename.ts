import { Schema } from 'effect';

const RenameHashSchema = Schema.String.pipe(Schema.pattern(/^[0-9a-f]{64}$/));

export const RenameSelectionSchema = Schema.Struct({
  assetId: Schema.UUID,
  locationKey: Schema.UUID,
});
export type RenameSelection = typeof RenameSelectionSchema.Type;

export const RenamePreviewRequestSchema = Schema.Struct({
  rootId: Schema.UUID,
  template: Schema.String,
  selections: Schema.Array(RenameSelectionSchema),
});
export type RenamePreviewRequest = typeof RenamePreviewRequestSchema.Type;

export const RenameUndoPreviewRequestSchema = Schema.Struct({
  rootId: Schema.UUID,
  completedOperationId: Schema.UUID,
});
export type RenameUndoPreviewRequest = typeof RenameUndoPreviewRequestSchema.Type;

export const RenamePreviewEntrySchema = Schema.Struct({
  assetId: Schema.UUID,
  locationKey: Schema.UUID,
  sourceName: Schema.String,
  targetName: Schema.String,
});
export type RenamePreviewEntry = typeof RenamePreviewEntrySchema.Type;

export const RenamePreviewResultSchema = Schema.Struct({
  previewId: Schema.UUID,
  planHash: RenameHashSchema,
  analysisHash: RenameHashSchema,
  entryCount: Schema.Number.pipe(Schema.int(), Schema.positive()),
  entries: Schema.Array(RenamePreviewEntrySchema),
});
export type RenamePreviewResult = typeof RenamePreviewResultSchema.Type;

export const RenameExecuteRequestSchema = Schema.Struct({
  previewId: Schema.UUID,
  planHash: RenameHashSchema,
});
export type RenameExecuteRequest = typeof RenameExecuteRequestSchema.Type;

export const RenameExecutionResultSchema = Schema.Struct({
  operationId: Schema.UUID,
  state: Schema.Literal('completed'),
  renamedCount: Schema.Number.pipe(Schema.int(), Schema.positive()),
});
export type RenameExecutionResult = typeof RenameExecutionResultSchema.Type;

export const RENAME_COMMANDS = {
  preview: 'rename_preview',
  undoPreview: 'rename_undo_preview',
  execute: 'rename_execute',
} as const;
