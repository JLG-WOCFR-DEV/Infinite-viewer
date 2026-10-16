import { Effect, Either } from 'effect';
import { describe, expect, it, vi } from 'vitest';
import { createSourceQueryRenameReader } from './source-query-rename-service';

const queryId = '00000000-0000-4000-8000-000000000011';
const operationId = '00000000-0000-4000-8000-000000000012';
const otherId = '00000000-0000-4000-8000-000000000013';
const summary = {
  queryId,
  operationId,
  kind: 'forward',
  parentOperationId: null,
  state: 'completed',
  entryCount: 1,
  revision: '1',
  createdAtMs: '10',
  updatedAtMs: '20',
  availableAction: 'undo',
};
const report = {
  queryId,
  operationId,
  state: 'completed',
  revision: '1',
  updatedAtMs: '20',
  attentionRequired: false,
  entryCount: 1,
  entries: [
    {
      rootId: otherId,
      entryIndex: 0,
      assetId: operationId,
      locationKey: otherId,
      sourceName: 'before.png',
      targetName: 'after.png',
      state: 'completed',
      updatedAtMs: '20',
      attentionRequired: false,
    },
  ],
};

describe('query rename read service', () => {
  it('decodes each dedicated command and accepts absent operations without retry', async () => {
    const calls: string[] = [];
    const reader = createSourceQueryRenameReader(async (command) => {
      calls.push(command);
      if (command.endsWith('operations_list')) return { queryId, operations: [summary], nextCursor: null };
      if (command.endsWith('operation_status')) return summary;
      return report;
    });
    expect((await Effect.runPromise(reader.listOperations({ queryId }))).operations).toEqual([summary]);
    expect(await Effect.runPromise(reader.operationStatus({ queryId, operationId }))).toEqual(summary);
    expect(await Effect.runPromise(reader.operationReport({ queryId, operationId }))).toEqual(report);
    expect(calls).toEqual([
      'rename_source_query_operations_list',
      'rename_source_query_operation_status',
      'rename_source_query_operation_report',
    ]);
    const empty = createSourceQueryRenameReader(async () => null);
    expect(await Effect.runPromise(empty.operationStatus({ queryId, operationId }))).toBeNull();
    expect(await Effect.runPromise(empty.operationReport({ queryId, operationId }))).toBeNull();
  });

  it('rejects an invalid request before native I/O', async () => {
    const invoke = vi.fn<() => Promise<null>>(async () => null);
    const reader = createSourceQueryRenameReader(invoke);
    const result = await Effect.runPromise(Effect.either(reader.listOperations({ queryId, limit: 101 })));
    expect(Either.getOrThrow(Either.flip(result)).code).toBe('invalidRequest');
    expect(invoke).not.toHaveBeenCalled();
  });

  it('rejects a valid-shaped response from another query or operation', async () => {
    const foreignPage = createSourceQueryRenameReader(async () => ({
      queryId: otherId,
      operations: [],
      nextCursor: null,
    }));
    await expect(Effect.runPromise(foreignPage.listOperations({ queryId }))).rejects.toThrow('n’a pas pu');
    await Promise.all(
      ['queryId', 'operationId'].map(async (key) => {
        const foreignStatus = createSourceQueryRenameReader(async () => ({ ...summary, [key]: otherId }));
        const foreignReport = createSourceQueryRenameReader(async () => ({ ...report, [key]: otherId }));
        await expect(
          Effect.runPromise(foreignStatus.operationStatus({ queryId, operationId })),
        ).rejects.toThrow('n’a pas pu');
        await expect(
          Effect.runPromise(foreignReport.operationReport({ queryId, operationId })),
        ).rejects.toThrow('n’a pas pu');
      }),
    );
  });

  it('refuses native evidence and preserves the original I/O failure without retrying', async () => {
    const native = createSourceQueryRenameReader(async () => ({ ...report, pathKey: 'native-capability' }));
    await expect(Effect.runPromise(native.operationReport({ queryId, operationId }))).rejects.toThrow(
      'n’a pas pu',
    );
    const failure = { code: 'unavailable', message: 'redacted' };
    const invoke = vi.fn<() => Promise<never>>(async () => {
      throw failure;
    });
    const reader = createSourceQueryRenameReader(invoke);
    const result = await Effect.runPromise(Effect.either(reader.operationStatus({ queryId, operationId })));
    expect(Either.getOrThrow(Either.flip(result)).cause).toBe(failure);
    expect(invoke).toHaveBeenCalledTimes(1);
  });
});
