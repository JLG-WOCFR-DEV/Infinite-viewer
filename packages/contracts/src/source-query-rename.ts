import { Schema } from 'effect';

import {
  RenameOperationEntryStateSchema,
  RenameOperationKindSchema,
  RenameOperationStateSchema,
} from './rename';

const Identity = Schema.UUID.pipe(Schema.filter((id) => id !== '00000000-0000-0000-0000-000000000000'));
const Decimal = (maximum: bigint) =>
  Schema.String.pipe(
    Schema.maxLength(20),
    Schema.pattern(/^(0|[1-9][0-9]*)$/),
    Schema.filter((value) => BigInt(value) <= maximum),
  );
const Revision = Decimal(18_446_744_073_709_551_615n);
const Timestamp = Decimal(9_223_372_036_854_775_807n);
const Count = Schema.Number.pipe(Schema.int(), Schema.between(1, 10_000));
const Cursor = Schema.String.pipe(
  Schema.pattern(/^ivq1_[0-9a-f]{32}_(0|[1-9][0-9]{0,18})_[0-9a-f]{32}$/),
  Schema.filter((value) => {
    const parts = value.split('_');
    return (
      parts[1] !== '0'.repeat(32) &&
      parts[3] !== '0'.repeat(32) &&
      BigInt(parts[2]!) <= 9_223_372_036_854_775_807n
    );
  }),
);
const cursorMatches = (queryId: string, cursor: string) =>
  cursor.split('_')[1] === queryId.replaceAll('-', '').toLowerCase();

export const SourceQueryRenameOperationsListRequestSchema = Schema.Struct({
  queryId: Identity,
  limit: Schema.optional(Schema.Number.pipe(Schema.int(), Schema.between(1, 100))),
  cursor: Schema.optional(Cursor),
}).pipe(
  Schema.filter((request) => request.cursor === undefined || cursorMatches(request.queryId, request.cursor)),
);
export type SourceQueryRenameOperationsListRequest = typeof SourceQueryRenameOperationsListRequestSchema.Type;

export const SourceQueryRenameOperationStatusRequestSchema = Schema.Struct({
  queryId: Identity,
  operationId: Identity,
});
export type SourceQueryRenameOperationStatusRequest =
  typeof SourceQueryRenameOperationStatusRequestSchema.Type;

export const SourceQueryRenameOperationSummarySchema = Schema.Struct({
  queryId: Identity,
  operationId: Identity,
  kind: RenameOperationKindSchema,
  parentOperationId: Schema.NullOr(Identity),
  state: RenameOperationStateSchema,
  entryCount: Count,
  revision: Revision,
  createdAtMs: Timestamp,
  updatedAtMs: Timestamp,
  availableAction: Schema.NullOr(Schema.Literal('undo', 'resume', 'reviewSourceQuery')),
}).pipe(
  Schema.filter((summary) => {
    if (BigInt(summary.createdAtMs) > BigInt(summary.updatedAtMs)) return false;
    if (
      summary.kind === 'undo'
        ? summary.parentOperationId === null ||
          summary.parentOperationId.toLowerCase() === summary.operationId.toLowerCase()
        : summary.parentOperationId !== null
    )
      return false;
    if (summary.availableAction === null) return true;
    if (summary.availableAction === 'undo')
      return summary.kind === 'forward' && summary.state === 'completed';
    if (summary.availableAction === 'reviewSourceQuery') return summary.state === 'needsAttention';
    return (
      summary.kind !== 'legacy' &&
      ['prepared', 'staging', 'publishing', 'catalogPending', 'rollingBack'].includes(summary.state)
    );
  }),
);
export type SourceQueryRenameOperationSummary = typeof SourceQueryRenameOperationSummarySchema.Type;

export const SourceQueryRenameOperationsPageSchema = Schema.Struct({
  queryId: Identity,
  operations: Schema.Array(SourceQueryRenameOperationSummarySchema).pipe(Schema.maxItems(100)),
  nextCursor: Schema.NullOr(Cursor),
}).pipe(
  Schema.filter((page) => {
    if (page.operations.some((operation) => operation.queryId.toLowerCase() !== page.queryId.toLowerCase()))
      return false;
    if (
      new Set(page.operations.map((operation) => operation.operationId.toLowerCase())).size !==
      page.operations.length
    )
      return false;
    if (page.nextCursor === null) return true;
    const last = page.operations.at(-1);
    const parts = page.nextCursor.split('_');
    return (
      last !== undefined &&
      cursorMatches(page.queryId, page.nextCursor) &&
      parts[2] === last.createdAtMs &&
      parts[3] === last.operationId.replaceAll('-', '').toLowerCase()
    );
  }),
);
export type SourceQueryRenameOperationsPage = typeof SourceQueryRenameOperationsPageSchema.Type;
export const SourceQueryRenameOperationStatusResultSchema = Schema.NullOr(
  SourceQueryRenameOperationSummarySchema,
);
export type SourceQueryRenameOperationStatusResult = typeof SourceQueryRenameOperationStatusResultSchema.Type;

export const SourceQueryRenameOperationReportEntrySchema = Schema.Struct({
  rootId: Identity,
  entryIndex: Schema.Number.pipe(Schema.int(), Schema.between(0, 9_999)),
  assetId: Identity,
  locationKey: Identity,
  sourceName: Schema.String,
  targetName: Schema.String,
  state: RenameOperationEntryStateSchema,
  updatedAtMs: Timestamp,
  attentionRequired: Schema.Boolean,
});
export const SourceQueryRenameOperationReportSchema = Schema.Struct({
  queryId: Identity,
  operationId: Identity,
  state: RenameOperationStateSchema,
  revision: Revision,
  updatedAtMs: Timestamp,
  attentionRequired: Schema.Boolean,
  entryCount: Count,
  entries: Schema.Array(SourceQueryRenameOperationReportEntrySchema).pipe(Schema.maxItems(10_000)),
}).pipe(
  Schema.filter((report) => {
    if (report.entryCount !== report.entries.length) return false;
    const locations = new Set<string>();
    for (const [index, entry] of report.entries.entries()) {
      if (
        entry.entryIndex !== index ||
        BigInt(entry.updatedAtMs) > BigInt(report.updatedAtMs) ||
        locations.has(entry.locationKey.toLowerCase())
      )
        return false;
      locations.add(entry.locationKey.toLowerCase());
      if (report.state === 'completed' && entry.state !== 'completed') return false;
    }
    return true;
  }),
);
export type SourceQueryRenameOperationReport = typeof SourceQueryRenameOperationReportSchema.Type;
export const SourceQueryRenameOperationReportResultSchema = Schema.NullOr(
  SourceQueryRenameOperationReportSchema,
);
export type SourceQueryRenameOperationReportResult = typeof SourceQueryRenameOperationReportResultSchema.Type;

export const SOURCE_QUERY_RENAME_COMMANDS = {
  operationsList: 'rename_source_query_operations_list',
  operationStatus: 'rename_source_query_operation_status',
  operationReport: 'rename_source_query_operation_report',
} as const;
