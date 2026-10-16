import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';
import {
  SOURCE_QUERY_RENAME_COMMANDS,
  SourceQueryRenameOperationsListRequestSchema,
  SourceQueryRenameOperationsPageSchema,
  SourceQueryRenameOperationSummarySchema,
  SourceQueryRenameOperationReportSchema,
} from './source-query-rename';

const queryId = '00000000-0000-4000-8000-000000000011';
const operationId = '00000000-0000-4000-8000-000000000012';
const rootId = '00000000-0000-4000-8000-000000000013';
const otherId = '00000000-0000-4000-8000-000000000014';
const cursor = `ivq1_${queryId.replaceAll('-', '')}_10_${operationId.replaceAll('-', '')}`;
const summary = {
  queryId,
  operationId,
  kind: 'forward',
  parentOperationId: null,
  state: 'completed',
  entryCount: 2,
  revision: '1',
  createdAtMs: '10',
  updatedAtMs: '20',
  availableAction: 'undo',
};
const options = { onExcessProperty: 'error' } as const;

function report() {
  return {
    queryId,
    operationId,
    state: 'completed',
    revision: '1',
    updatedAtMs: '20',
    attentionRequired: false,
    entryCount: 2,
    entries: [rootId, otherId].map((root, entryIndex) => ({
      rootId: root,
      entryIndex,
      assetId: operationId,
      locationKey: root,
      sourceName: 'before.png',
      targetName: `after-${entryIndex}.png`,
      state: 'completed',
      updatedAtMs: '20',
      attentionRequired: false,
    })),
  };
}

describe('query rename journal boundary', () => {
  it('accepts a query-bound cursor and refuses root DTOs, foreign cursors and invalid boundaries', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenameOperationsListRequestSchema, options);
    expect(decode({ queryId, cursor, limit: 100 })).toEqual({ queryId, cursor, limit: 100 });
    for (const request of [
      { rootId, limit: 1 },
      { queryId, rootId },
      { queryId, limit: 0 },
      { queryId, limit: 101 },
      { queryId, cursor: cursor.replace(queryId.replaceAll('-', ''), otherId.replaceAll('-', '')) },
      { queryId, cursor: `ivr1_${'0'.repeat(80)}` },
      { queryId, cursor: cursor.replace('_10_', '_010_') },
      { queryId, cursor: cursor.replace('_10_', '_9223372036854775808_') },
      { queryId: '00000000-0000-0000-0000-000000000000' },
    ])
      expect(() => decode(request)).toThrow(/Expected|missing|Unexpected|refinement/u);
    expect(SOURCE_QUERY_RENAME_COMMANDS.operationsList).toBe('rename_source_query_operations_list');
  });

  it('requires every page operation and cursor to belong to its query and last boundary', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenameOperationsPageSchema, options);
    expect(decode({ queryId, operations: [summary], nextCursor: cursor }).operations).toHaveLength(1);
    for (const page of [
      { queryId, operations: [{ ...summary, queryId: otherId }], nextCursor: null },
      { queryId, operations: [summary, summary], nextCursor: null },
      { queryId, operations: [], nextCursor: cursor },
      { queryId, operations: [summary], nextCursor: cursor.replace('_10_', '_9_') },
      {
        queryId,
        operations: [summary],
        nextCursor: cursor.replace(operationId.replaceAll('-', ''), otherId.replaceAll('-', '')),
      },
    ])
      expect(() => decode(page)).toThrow(/Expected|missing|Unexpected|refinement/u);
  });

  it('fences action, parent lineage, canonical integer and root namespace contradictions', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenameOperationSummarySchema, options);
    expect(decode(summary).availableAction).toBe('undo');
    expect(
      decode({ ...summary, state: 'needsAttention', availableAction: 'reviewSourceQuery' }).availableAction,
    ).toBe('reviewSourceQuery');
    for (const invalid of [
      { rootId },
      { availableAction: 'reviewRoot' },
      { state: 'prepared' },
      { parentOperationId: otherId },
      { kind: 'undo', parentOperationId: operationId },
      { updatedAtMs: '9' },
      { revision: '01' },
      { revision: '18446744073709551616' },
      { state: 'completed', availableAction: 'resume' },
    ])
      expect(() => decode({ ...summary, ...invalid })).toThrow(/Expected|missing|Unexpected|refinement/u);
  });

  it('preserves distinct locations of the same asset across real roots and rejects partial or native reports', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenameOperationReportSchema, options);
    const valid = report();
    expect(decode(valid).entries.map((entry) => entry.rootId)).toEqual([rootId, otherId]);
    expect(() => decode({ ...valid, rootId: queryId })).toThrow(/Expected|missing|Unexpected|refinement/u);
    expect(() => decode({ ...valid, entries: valid.entries.slice(0, 1) })).toThrow(
      /Expected|missing|Unexpected|refinement/u,
    );
    for (const patch of [
      { locationKey: rootId },
      { entryIndex: 0 },
      { updatedAtMs: '21' },
      { state: 'published' },
      { pathKey: 'opaque-native-path' },
    ])
      expect(() =>
        decode({ ...valid, entries: [valid.entries[0], { ...valid.entries[1], ...patch }] }),
      ).toThrow(/Expected|missing|Unexpected|refinement/u);
  });
});
