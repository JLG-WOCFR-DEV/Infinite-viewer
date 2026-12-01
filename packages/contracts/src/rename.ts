import { Schema } from 'effect';

import { UuidSchema } from './uuid';

const RenameHashSchema = Schema.String.check(Schema.isPattern(/^[0-9a-f]{64}$/));
const RenameDecimalStringSchema = Schema.String.check(Schema.isPattern(/^(0|[1-9][0-9]*)$/));
const RenameOperationsCursorSchema = Schema.String.check(Schema.isPattern(/^ivr1_[0-9a-f]{80}$/));
const U64_MAX = 18_446_744_073_709_551_615n;
const I64_MAX = 9_223_372_036_854_775_807n;
const RenameRevisionSchema = RenameDecimalStringSchema.check(
  Schema.makeFilter((value) => BigInt(value) <= U64_MAX),
);
const RenameTimestampSchema = RenameDecimalStringSchema.check(
  Schema.makeFilter((value) => BigInt(value) <= I64_MAX),
);

export const RenameSelectionSchema = Schema.Struct({
  assetId: UuidSchema,
  locationKey: UuidSchema,
});
export type RenameSelection = typeof RenameSelectionSchema.Type;

export const RenamePreviewRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  template: Schema.String,
  selections: Schema.Array(RenameSelectionSchema),
});
export type RenamePreviewRequest = typeof RenamePreviewRequestSchema.Type;

export const RenameUndoPreviewRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  completedOperationId: UuidSchema,
});
export type RenameUndoPreviewRequest = typeof RenameUndoPreviewRequestSchema.Type;

export const RenamePreviewEntrySchema = Schema.Struct({
  assetId: UuidSchema,
  locationKey: UuidSchema,
  sourceName: Schema.String,
  targetName: Schema.String,
});
export type RenamePreviewEntry = typeof RenamePreviewEntrySchema.Type;

export const RenamePreviewResultSchema = Schema.Struct({
  previewId: UuidSchema,
  planHash: RenameHashSchema,
  analysisHash: RenameHashSchema,
  entryCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  entries: Schema.Array(RenamePreviewEntrySchema),
});
export type RenamePreviewResult = typeof RenamePreviewResultSchema.Type;

export const RenameExecuteRequestSchema = Schema.Struct({
  previewId: UuidSchema,
  planHash: RenameHashSchema,
});
export type RenameExecuteRequest = typeof RenameExecuteRequestSchema.Type;

export const RenameExecutionResultSchema = Schema.Struct({
  operationId: UuidSchema,
  state: Schema.Literal('completed'),
  renamedCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
});
export type RenameExecutionResult = typeof RenameExecutionResultSchema.Type;

export const RenameOperationKindSchema = Schema.Literals(['legacy', 'forward', 'undo']);
export type RenameOperationKind = typeof RenameOperationKindSchema.Type;

export const RenameOperationStateSchema = Schema.Literals([
  'prepared',
  'staging',
  'publishing',
  'catalogPending',
  'rollingBack',
  'completed',
  'rolledBack',
  'cancelled',
  'needsAttention',
]);
export type RenameOperationState = typeof RenameOperationStateSchema.Type;

export const RenameOperationAvailableActionSchema = Schema.Literals(['undo', 'resume', 'reviewRoot']);
export type RenameOperationAvailableAction = typeof RenameOperationAvailableActionSchema.Type;

export const RenameOperationSummarySchema = Schema.Struct({
  operationId: UuidSchema,
  rootId: UuidSchema,
  kind: RenameOperationKindSchema,
  parentOperationId: Schema.NullOr(UuidSchema),
  state: RenameOperationStateSchema,
  entryCount: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 10_000 })),
  revision: RenameRevisionSchema,
  createdAtMs: RenameTimestampSchema,
  updatedAtMs: RenameTimestampSchema,
  availableAction: Schema.NullOr(RenameOperationAvailableActionSchema),
}).check(
  Schema.makeFilter((summary) => {
    const lineageIsValid =
      summary.kind === 'undo'
        ? summary.parentOperationId !== null &&
          summary.parentOperationId.toLowerCase() !== summary.operationId.toLowerCase()
        : summary.parentOperationId === null;
    if (!lineageIsValid || BigInt(summary.createdAtMs) > BigInt(summary.updatedAtMs)) return false;
    if (summary.availableAction === null) return true;
    if (summary.availableAction === 'undo') {
      return summary.kind === 'forward' && summary.state === 'completed';
    }
    if (summary.availableAction === 'reviewRoot') return summary.state === 'needsAttention';
    return (
      summary.kind !== 'legacy' &&
      (summary.state === 'prepared' ||
        summary.state === 'staging' ||
        summary.state === 'publishing' ||
        summary.state === 'catalogPending' ||
        summary.state === 'rollingBack')
    );
  }),
);
export type RenameOperationSummary = typeof RenameOperationSummarySchema.Type;

export const RenameOperationsListRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  limit: Schema.optional(Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 100 }))),
  cursor: Schema.optional(RenameOperationsCursorSchema),
});
export type RenameOperationsListRequest = typeof RenameOperationsListRequestSchema.Type;

export const RenameOperationsPageSchema = Schema.Struct({
  operations: Schema.Array(RenameOperationSummarySchema),
  nextCursor: Schema.NullOr(RenameOperationsCursorSchema),
});
export type RenameOperationsPage = typeof RenameOperationsPageSchema.Type;

export const RenameOperationStatusRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  operationId: UuidSchema,
});
export type RenameOperationStatusRequest = typeof RenameOperationStatusRequestSchema.Type;

export const RenameOperationStatusResultSchema = Schema.NullOr(RenameOperationSummarySchema);
export type RenameOperationStatusResult = typeof RenameOperationStatusResultSchema.Type;

export const RenameOperationEntryStateSchema = Schema.Literals([
  'planned',
  'staged',
  'published',
  'catalogued',
  'rollingBack',
  'rolledBack',
  'completed',
  'cancelled',
  'needsAttention',
]);
export type RenameOperationEntryState = typeof RenameOperationEntryStateSchema.Type;

export const RenameOperationReportEntrySchema = Schema.Struct({
  entryIndex: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 0, maximum: 9_999 })),
  assetId: UuidSchema,
  locationKey: UuidSchema,
  sourceName: Schema.String,
  targetName: Schema.String,
  state: RenameOperationEntryStateSchema,
  updatedAtMs: RenameTimestampSchema,
  attentionRequired: Schema.Boolean,
});
export type RenameOperationReportEntry = typeof RenameOperationReportEntrySchema.Type;

export const RenameOperationReportSchema = Schema.Struct({
  operationId: UuidSchema,
  rootId: UuidSchema,
  state: RenameOperationStateSchema,
  revision: RenameRevisionSchema,
  updatedAtMs: RenameTimestampSchema,
  attentionRequired: Schema.Boolean,
  entryCount: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 10_000 })),
  entries: Schema.Array(RenameOperationReportEntrySchema),
}).check(
  Schema.makeFilter((report) => {
    if (report.entries.length !== report.entryCount) return false;
    const assetIds = new Set<string>();
    const locationKeys = new Set<string>();
    for (const [index, entry] of report.entries.entries()) {
      if (
        entry.entryIndex !== index ||
        BigInt(entry.updatedAtMs) > BigInt(report.updatedAtMs) ||
        assetIds.has(entry.assetId.toLowerCase()) ||
        locationKeys.has(entry.locationKey.toLowerCase())
      ) {
        return false;
      }
      assetIds.add(entry.assetId.toLowerCase());
      locationKeys.add(entry.locationKey.toLowerCase());
    }
    return report.state !== 'completed' || report.entries.every((entry) => entry.state === 'completed');
  }),
);
export type RenameOperationReport = typeof RenameOperationReportSchema.Type;

export const RenameOperationReportResultSchema = Schema.NullOr(RenameOperationReportSchema);
export type RenameOperationReportResult = typeof RenameOperationReportResultSchema.Type;

export const RenameResumePrepareRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  operationId: UuidSchema,
  revision: RenameRevisionSchema,
});
export type RenameResumePrepareRequest = typeof RenameResumePrepareRequestSchema.Type;

export const RenameResumePrepareResultSchema = Schema.Struct({
  resumeToken: UuidSchema,
});
export type RenameResumePrepareResult = typeof RenameResumePrepareResultSchema.Type;

export const RenameResumeExecuteRequestSchema = Schema.Struct({
  rootId: UuidSchema,
  operationId: UuidSchema,
  revision: RenameRevisionSchema,
  resumeToken: UuidSchema,
});
export type RenameResumeExecuteRequest = typeof RenameResumeExecuteRequestSchema.Type;

export const RenameResumeResultSchema = Schema.Struct({
  rootId: UuidSchema,
  operationId: UuidSchema,
  state: Schema.Literals(['completed', 'rolledBack', 'cancelled', 'needsAttention']),
  revision: RenameRevisionSchema,
  entryCount: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 10_000 })),
  locationKeys: Schema.Array(UuidSchema),
}).check(
  Schema.makeFilter(
    (result) =>
      result.locationKeys.length === result.entryCount &&
      new Set(result.locationKeys.map((locationKey) => locationKey.toLowerCase())).size ===
        result.locationKeys.length,
  ),
);
export type RenameResumeResult = typeof RenameResumeResultSchema.Type;

export const RENAME_COMMANDS = {
  preview: 'rename_preview',
  undoPreview: 'rename_undo_preview',
  execute: 'rename_execute',
  operationsList: 'rename_operations_list',
  operationStatus: 'rename_operation_status',
  operationReport: 'rename_operation_report',
  resumePrepare: 'rename_resume_prepare',
  resumeExecute: 'rename_resume_execute',
} as const;
