import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import {
  SourceQueryRenameOperationsPageSchema,
  SourceQueryRenameOperationStatusResultSchema,
  SourceQueryRenameOperationReportResultSchema,
} from '@infinite-viewer/contracts';

/** Uses real registered commands after a root rename to prove query history cannot expose it. */
export async function assertNativeQueryRenameNamespace(queryId: string, rootId: string): Promise<void> {
  const observed = await browser.tauri.execute(
    async ({ core }, ids) => {
      const payload = { queryId: ids.queryId, limit: 100 };
      const page = await core.invoke('rename_source_query_operations_list', { payload });
      const root = await core.invoke('rename_operations_list', { payload: { rootId: ids.rootId, limit: 1 } });
      const operations = Reflect.get(root ?? {}, 'operations');
      if (!Array.isArray(operations) || operations.length !== 1)
        throw new Error('Missing completed root rename');
      const operationId = Reflect.get(operations[0] ?? {}, 'operationId');
      const statusPayload = { queryId: ids.queryId, operationId };
      const status = await core.invoke('rename_source_query_operation_status', { payload: statusPayload });
      const report = await core.invoke('rename_source_query_operation_report', { payload: statusPayload });
      let rejected: unknown;
      try {
        await core.invoke('rename_source_query_operations_list', {
          payload: { queryId: ids.queryId, limit: 101 },
        });
      } catch (error) {
        rejected = error;
      }
      return { page, status, report, rejected };
    },
    { queryId, rootId },
  );
  const options = { onExcessProperty: 'error' } as const;
  const page = Schema.decodeUnknownSync(SourceQueryRenameOperationsPageSchema, options)(observed.page);
  expect(page).toEqual({ queryId, operations: [], nextCursor: null });
  expect(
    Schema.decodeUnknownSync(SourceQueryRenameOperationStatusResultSchema, options)(observed.status),
  ).toBeNull();
  expect(
    Schema.decodeUnknownSync(SourceQueryRenameOperationReportResultSchema, options)(observed.report),
  ).toBeNull();
  expect(Reflect.get(observed.rejected ?? {}, 'code')).toBe('invalidRequest');
}
