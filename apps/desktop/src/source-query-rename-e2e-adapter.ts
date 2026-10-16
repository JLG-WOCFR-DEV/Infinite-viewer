import {
  SOURCE_QUERY_RENAME_COMMANDS,
  SOURCE_QUERY_RENAME_MUTATION_COMMANDS,
  SourceQueryRenamePreviewRequestSchema,
  SourceQueryRenameUndoPreviewRequestSchema,
  SourceQueryRenameExecuteRequestSchema,
  SourceQueryRenameOperationsListRequestSchema,
  SourceQueryRenameOperationStatusRequestSchema,
  type SourceQueryRenamePreviewResult,
  type SourceQueryRenameOperationSummary,
  type BrowseAsset,
  type SourceQuery,
  type BrowseClassificationFilter,
  type BrowseSort,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';

interface Ports {
  readonly query: (queryId: string) => SourceQuery | undefined;
  readonly rows: (
    queryId: string,
    filter: BrowseClassificationFilter,
    sort: BrowseSort,
  ) => ReadonlyArray<{ readonly itemId: string; readonly asset: BrowseAsset }>;
  readonly applyNames: (preview: SourceQueryRenamePreviewResult) => void;
}

const makePreview = (
  queryId: string,
  expectedRevision: string,
  entries: SourceQueryRenamePreviewResult['entries'],
) => ({
  queryId,
  expectedRevision,
  entries,
  entryCount: entries.length,
  operationId: crypto.randomUUID(),
  previewToken: crypto.randomUUID(),
  planHash: 'a'.repeat(64),
  analysisHash: 'b'.repeat(64),
});

/** Browser-only deterministic chrome fixture. Real filesystem recovery is qualified by native E2E. */
export function createSourceQueryRenameE2EAdapter(ports: Ports) {
  const previews = new Map<string, SourceQueryRenamePreviewResult>();
  let operations: ReadonlyArray<SourceQueryRenameOperationSummary> = [];
  let previewDelay = 0;
  let previewCalls = 0;
  let executeCalls = 0;
  const remember = (preview: SourceQueryRenamePreviewResult) => {
    previews.set(preview.operationId, preview);
    return preview;
  };
  return {
    setPreviewDelay: (value: number) => {
      previewDelay = Schema.decodeUnknownSync(Schema.Number.pipe(Schema.int(), Schema.between(0, 5000)))(
        value,
      );
    },
    counts: () => ({ preview: previewCalls, execute: executeCalls }),
    invoke: async (command: string, payload: unknown): Promise<unknown> => {
      if (command === SOURCE_QUERY_RENAME_MUTATION_COMMANDS.preview) {
        const request = Schema.decodeUnknownSync(SourceQueryRenamePreviewRequestSchema)(payload);
        previewCalls += 1;
        const rows = new Map(
          ports.rows(request.queryId, request.filter, request.sort).map((row) => [row.itemId, row.asset]),
        );
        const unique = new Map<string, BrowseAsset>();
        for (const itemId of request.itemIds) {
          const asset = rows.get(itemId);
          if (!asset) throw { code: 'stalePreview', message: 'Sélection expirée.' };
          unique.set(asset.locationKey, asset);
        }
        const entries = [...unique.values()].map((asset, index) => ({
          rootId: asset.rootId,
          assetId: asset.assetId,
          locationKey: asset.locationKey,
          sourceName: asset.fileName,
          targetName: request.template
            .replace(/\{seq:(0+)\}/gu, (_match: string, digits: string) =>
              String(index + 1).padStart(digits.length, '0'),
            )
            .replaceAll('{name}', asset.fileName.replace(/\.[^.]+$/u, ''))
            .replaceAll('{ext}', asset.fileName.split('.').at(-1) ?? ''),
        }));
        const preview = remember(makePreview(request.queryId, request.expectedRevision, entries));
        if (previewDelay) await new Promise((resolve) => window.setTimeout(resolve, previewDelay));
        return preview;
      }
      if (command === SOURCE_QUERY_RENAME_MUTATION_COMMANDS.undoPreview) {
        const request = Schema.decodeUnknownSync(SourceQueryRenameUndoPreviewRequestSchema)(payload);
        const original = previews.get(request.completedOperationId);
        if (!original || original.queryId !== request.queryId) throw new Error('Missing query undo fixture');
        const preview = remember(
          makePreview(
            request.queryId,
            request.expectedRevision,
            original.entries.map((entry) => ({
              ...entry,
              sourceName: entry.targetName,
              targetName: entry.sourceName,
            })),
          ),
        );
        operations = [
          {
            queryId: request.queryId,
            operationId: preview.operationId,
            kind: 'undo',
            parentOperationId: original.operationId,
            state: 'prepared',
            entryCount: preview.entryCount,
            revision: '1',
            createdAtMs: String(operations.length + 1),
            updatedAtMs: String(operations.length + 1),
            availableAction: 'resume',
          },
          ...operations,
        ];
        return preview;
      }
      if (command === SOURCE_QUERY_RENAME_MUTATION_COMMANDS.execute) {
        const request = Schema.decodeUnknownSync(SourceQueryRenameExecuteRequestSchema)(payload);
        const preview = previews.get(request.operationId);
        if (
          !preview ||
          preview.queryId !== request.queryId ||
          preview.previewToken !== request.previewToken ||
          preview.planHash !== request.planHash ||
          preview.expectedRevision !== request.expectedRevision
        )
          throw { code: 'stalePreview', message: 'Confirmation expirée.' };
        executeCalls += 1;
        const previous = operations.find((operation) => operation.operationId === request.operationId);
        if (previous?.state !== 'completed') {
          ports.applyNames(preview);
          const operation: SourceQueryRenameOperationSummary = {
            queryId: request.queryId,
            operationId: request.operationId,
            kind: previous?.kind ?? 'forward',
            parentOperationId: previous?.parentOperationId ?? null,
            state: 'completed',
            entryCount: preview.entryCount,
            revision: '2',
            createdAtMs: previous?.createdAtMs ?? String(operations.length + 1),
            updatedAtMs: String(operations.length + 2),
            availableAction: previous?.kind === 'undo' ? null : 'undo',
          };
          operations = [
            operation,
            ...operations
              .filter((entry) => entry.operationId !== operation.operationId)
              .map((entry) =>
                entry.operationId === operation.parentOperationId
                  ? { ...entry, availableAction: null }
                  : entry,
              ),
          ];
        }
        return {
          queryId: request.queryId,
          operationId: request.operationId,
          state: 'completed',
          revision: '2',
          entryCount: preview.entryCount,
        };
      }
      if (command === SOURCE_QUERY_RENAME_COMMANDS.operationsList) {
        const request = Schema.decodeUnknownSync(SourceQueryRenameOperationsListRequestSchema)(payload);
        return {
          queryId: request.queryId,
          operations: operations.filter((operation) => operation.queryId === request.queryId),
          nextCursor: null,
        };
      }
      const request = Schema.decodeUnknownSync(SourceQueryRenameOperationStatusRequestSchema)(payload);
      const operation = operations.find(
        (entry) => entry.queryId === request.queryId && entry.operationId === request.operationId,
      );
      if (!operation) return null;
      if (command === SOURCE_QUERY_RENAME_COMMANDS.operationStatus) return operation;
      const preview = previews.get(operation.operationId)!;
      return {
        queryId: request.queryId,
        operationId: operation.operationId,
        state: operation.state,
        revision: operation.revision,
        updatedAtMs: operation.updatedAtMs,
        attentionRequired: false,
        entryCount: preview.entryCount,
        entries: preview.entries.map((entry, entryIndex) => ({
          ...entry,
          entryIndex,
          state: 'completed',
          updatedAtMs: operation.updatedAtMs,
          attentionRequired: false,
        })),
      };
    },
  };
}
