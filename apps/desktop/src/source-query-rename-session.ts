import type {
  SourceQueryRenameOperationSummary,
  SourceQueryRenamePreviewResult,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import type { RenamePanelDriver, RenamePanelPreview } from './components/rename-panel-driver';
import {
  sourceQueryRenameMutator,
  SourceQueryRenameMutationError,
} from './services/source-query-rename-mutation-service';
import { sourceQueryRenameReader } from './services/source-query-rename-service';
import { readSourceQuery } from './services/source-query-service';
import type { SourceQueryWorkspace } from './source-query-workspace';

export type SourceQueryRenameHistory = SourceQueryRenameOperationSummary & {
  readonly availableAction: 'undo' | 'resume' | 'reviewSourceQuery';
};

export interface SourceQueryRenameSession {
  readonly queryId: string;
  readonly expectedRevision: string;
  readonly itemIds: ReadonlyArray<string>;
  readonly historyOperation?: SourceQueryRenameHistory;
  readonly driver: RenamePanelDriver;
}

interface RenameSessionPorts {
  readonly mutator: typeof sourceQueryRenameMutator;
  readonly reader: typeof sourceQueryRenameReader;
  readonly readQuery: typeof readSourceQuery;
  readonly refreshHistory: () => Promise<void>;
  readonly invalidateResume: (operationId: string) => Promise<void>;
  readonly focus: () => boolean;
  readonly sourceNames?: ReadonlyArray<{ readonly rootId: string; readonly name: string }>;
}

const stale = () =>
  new SourceQueryRenameMutationError({
    code: 'stalePreview',
    message: 'La sélection ou la vue a changé. Rouvrez le renommage.',
  });
const retryable = (cause: unknown) =>
  cause instanceof SourceQueryRenameMutationError && cause.code === 'indeterminate';

/** Freeze all display identities, including those outside the resident browse window. */
export function createSourceQueryRenameSession(
  workspace: SourceQueryWorkspace,
  ports: RenameSessionPorts,
  historyOperation?: SourceQueryRenameHistory,
): SourceQueryRenameSession | null {
  const snapshot = workspace.getSnapshot();
  const { query, page, view } = snapshot.session;
  if (!query || !page || snapshot.opening || snapshot.session.loading || snapshot.error) return null;
  if (historyOperation && historyOperation.queryId !== query.queryId) return null;
  const itemIds = [...snapshot.selection.selectedLocationKeys];
  if (!historyOperation && itemIds.length === 0) return null;
  const includeSelection = historyOperation === undefined;
  const intentKey = workspace.getRenameIntentKey(includeSelection);
  const isCurrent = () =>
    workspace.getRenameIntentKey(includeSelection) === intentKey &&
    workspace.getSnapshot().session.queryId === query.queryId;
  const labels = new Map(ports.sourceNames?.map((source) => [source.rootId, source.name]));
  const label = (rootId: string) =>
    labels.get(rootId) ??
    (query.sourceIds.includes(rootId) ? `Source ${query.sourceIds.indexOf(rootId) + 1}` : 'Source retirée');
  const check = () => (isCurrent() ? Effect.void : Effect.fail(stale()));
  const refreshView = workspace.beginFileAction(isCurrent);
  const refresh = async () => {
    if (!isCurrent()) return;
    try {
      await refreshView(ports.focus());
    } finally {
      if (isCurrent()) await ports.refreshHistory();
    }
  };
  const undo = (operationId: string, expectedCount: number): Effect.Effect<RenamePanelPreview, unknown> =>
    Effect.gen(function* () {
      yield* check();
      const header = yield* ports.readQuery(query.queryId);
      yield* check();
      const preview = yield* ports.mutator.undoPreview({
        queryId: query.queryId,
        expectedRevision: String(header.revision),
        completedOperationId: operationId,
      });
      yield* check();
      if (preview.entryCount !== expectedCount) return yield* Effect.fail(stale());
      return wrap(preview);
    });
  const wrap = (preview: SourceQueryRenamePreviewResult): RenamePanelPreview => ({
    operationId: preview.operationId,
    entryCount: preview.entryCount,
    entries: preview.entries.map((entry) => ({ ...entry, sourceLabel: label(entry.rootId) })),
    execute: Effect.gen(function* () {
      yield* check();
      const result = yield* ports.mutator.execute({
        queryId: preview.queryId,
        expectedRevision: preview.expectedRevision,
        operationId: preview.operationId,
        previewToken: preview.previewToken,
        planHash: preview.planHash,
      });
      yield* check();
      if (result.entryCount !== preview.entryCount || result.state !== 'completed')
        return yield* Effect.fail(
          new SourceQueryRenameMutationError({
            code: 'manualAttention',
            message: 'Le renommage demande une vérification dans l’historique.',
          }),
        );
      return { operationId: result.operationId, completedCount: result.entryCount, refresh };
    }),
    undo: Effect.suspend(() => undo(preview.operationId, preview.entryCount)),
  });
  const driver: RenamePanelDriver = {
    contextKey: `${query.queryId}:${intentKey}:${historyOperation?.operationId ?? 'selection'}`,
    selectionCount: itemIds.length,
    refreshHint: 'Rouvrez la vue pour actualiser les noms affichés.',
    isCurrent,
    preview: (template) =>
      Effect.gen(function* () {
        yield* check();
        if (itemIds.length > 10_000)
          return yield* Effect.fail(
            new SourceQueryRenameMutationError({
              code: 'invalidRequest',
              message:
                'Sélectionnez au maximum 10 000 images pour un renommage. La sélection complète a été conservée.',
            }),
          );
        const preview = yield* ports.mutator.preview({
          queryId: query.queryId,
          expectedRevision: String(page.revision),
          itemIds,
          ...view,
          template,
        });
        yield* check();
        return wrap(preview);
      }),
    undo,
    report: (operationId) =>
      check().pipe(
        Effect.zipRight(ports.reader.operationReport({ queryId: query.queryId, operationId })),
        Effect.map((report) =>
          report
            ? {
                ...report,
                entries: report.entries.map((entry) => ({ ...entry, sourceLabel: label(entry.rootId) })),
              }
            : null,
        ),
      ),
    prepareResume: (history) =>
      check().pipe(
        Effect.zipRight(
          ports.mutator.prepareResume({
            queryId: query.queryId,
            operationId: history.operationId,
            revision: history.revision,
          }),
        ),
        Effect.map((prepared) => prepared.resumeToken),
      ),
    resume: (history, resumeToken) =>
      Effect.gen(function* () {
        yield* check();
        const result = yield* ports.mutator.resume({
          queryId: query.queryId,
          operationId: history.operationId,
          revision: history.revision,
          resumeToken,
        });
        yield* check();
        if (result.entryCount !== history.entryCount) return yield* Effect.fail(stale());
        return { state: result.state, refresh };
      }),
    invalidateResume: ports.invalidateResume,
    executionLost: ports.refreshHistory,
    retryableExecution: retryable,
    retryableResume: retryable,
    invalidatingResume: (cause) =>
      cause instanceof SourceQueryRenameMutationError &&
      (cause.code === 'staleResume' || cause.code === 'resumeUnavailable'),
  };
  return {
    queryId: query.queryId,
    expectedRevision: String(page.revision),
    itemIds,
    driver,
    ...(historyOperation ? { historyOperation } : {}),
  };
}
