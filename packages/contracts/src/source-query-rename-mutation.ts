import { Schema } from 'effect';

import { BrowseClassificationFilterSchema, BrowseSortSchema } from './browse';

const Id = Schema.UUID.pipe(Schema.filter((id) => id !== '00000000-0000-0000-0000-000000000000'));
const decimal = (max: bigint) =>
  Schema.String.pipe(
    Schema.maxLength(20),
    Schema.pattern(/^(0|[1-9][0-9]*)$/),
    Schema.filter((value) => BigInt(value) <= max),
  );
const QueryRevision = decimal(9_223_372_036_854_775_807n);
const OperationRevision = decimal(18_446_744_073_709_551_615n);
const Hash = Schema.String.pipe(Schema.pattern(/^[0-9a-f]{64}$/));
const Count = Schema.Number.pipe(Schema.int(), Schema.between(1, 10_000));
const Context = { queryId: Id, expectedRevision: QueryRevision };

export const SourceQueryRenamePreviewRequestSchema = Schema.Struct({
  ...Context,
  itemIds: Schema.Array(Id).pipe(
    Schema.minItems(1),
    Schema.maxItems(10_000),
    Schema.filter((ids) => new Set(ids.map((id) => id.toLowerCase())).size === ids.length),
  ),
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  template: Schema.String.pipe(Schema.minLength(1), Schema.maxLength(4096)),
});
export type SourceQueryRenamePreviewRequest = typeof SourceQueryRenamePreviewRequestSchema.Type;
export const SourceQueryRenameUndoPreviewRequestSchema = Schema.Struct({
  ...Context,
  completedOperationId: Id,
});
export type SourceQueryRenameUndoPreviewRequest = typeof SourceQueryRenameUndoPreviewRequestSchema.Type;
export const SourceQueryRenamePreviewEntrySchema = Schema.Struct({
  rootId: Id,
  assetId: Id,
  locationKey: Id,
  sourceName: Schema.String,
  targetName: Schema.String,
});
export const SourceQueryRenamePreviewResultSchema = Schema.Struct({
  ...Context,
  operationId: Id,
  previewToken: Id,
  planHash: Hash,
  analysisHash: Hash,
  entryCount: Count,
  entries: Schema.Array(SourceQueryRenamePreviewEntrySchema).pipe(
    Schema.minItems(1),
    Schema.maxItems(10_000),
  ),
}).pipe(
  Schema.filter(
    (result) =>
      result.entries.length === result.entryCount &&
      result.previewToken.toLowerCase() !== result.operationId.toLowerCase() &&
      new Set(result.entries.map((entry) => entry.locationKey.toLowerCase())).size === result.entries.length,
  ),
);
export type SourceQueryRenamePreviewResult = typeof SourceQueryRenamePreviewResultSchema.Type;
export const SourceQueryRenameExecuteRequestSchema = Schema.Struct({
  ...Context,
  operationId: Id,
  previewToken: Id,
  planHash: Hash,
});
export type SourceQueryRenameExecuteRequest = typeof SourceQueryRenameExecuteRequestSchema.Type;
export const SourceQueryRenameMutationResultSchema = Schema.Struct({
  queryId: Id,
  operationId: Id,
  state: Schema.Literal('completed', 'rolledBack', 'cancelled', 'needsAttention'),
  revision: OperationRevision,
  entryCount: Count,
});
export type SourceQueryRenameMutationResult = typeof SourceQueryRenameMutationResultSchema.Type;
export const SourceQueryRenameResumePrepareRequestSchema = Schema.Struct({
  queryId: Id,
  operationId: Id,
  revision: OperationRevision,
});
export type SourceQueryRenameResumePrepareRequest = typeof SourceQueryRenameResumePrepareRequestSchema.Type;
export const SourceQueryRenameResumePrepareResultSchema = Schema.Struct({
  queryId: Id,
  operationId: Id,
  revision: OperationRevision,
  resumeToken: Id,
});
export type SourceQueryRenameResumePrepareResult = typeof SourceQueryRenameResumePrepareResultSchema.Type;
export const SourceQueryRenameResumeExecuteRequestSchema = SourceQueryRenameResumePrepareResultSchema;
export type SourceQueryRenameResumeExecuteRequest = typeof SourceQueryRenameResumeExecuteRequestSchema.Type;

export const SOURCE_QUERY_RENAME_MUTATION_COMMANDS = {
  preview: 'rename_source_query_preview',
  undoPreview: 'rename_source_query_undo_preview',
  execute: 'rename_source_query_execute',
  prepareResume: 'rename_source_query_resume_prepare',
  resume: 'rename_source_query_resume_execute',
} as const;
