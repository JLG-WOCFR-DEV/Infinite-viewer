import type {
  RenameExecutionResult,
  RenameOperationSummary,
  RenamePreviewResult,
  RenameResumeResult,
  RenameSelection,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useMemo } from 'react';
import {
  executeRenamePreview,
  executeRenameResume,
  getRenameOperationReport,
  isInvalidatingRenameResumeError,
  isRetryableRenameExecutionError,
  isRetryableRenameResumeError,
  prepareRenamePreview,
  prepareRenameResume,
  prepareRenameUndoPreview,
} from '../services/rename-service';
import { useLibraryStore } from '../stores/use-library-store';
import type { RenamePanelDriver, RenamePanelPreview } from './rename-panel-driver';
import { RenamePanelView } from './rename-panel-view';

interface RenamePanelProps {
  readonly rootId: string;
  readonly selections: ReadonlyArray<RenameSelection>;
  readonly historyOperation?: RenameOperationSummary & {
    readonly availableAction: 'undo' | 'resume' | 'reviewRoot';
  };
  readonly onClose: () => void;
  readonly onCompleted: (
    preview: RenamePreviewResult,
    result: RenameExecutionResult,
    kind: 'forward' | 'undo',
  ) => Promise<void>;
  readonly onResumeCompleted: (result: RenameResumeResult) => Promise<void>;
  readonly onResumeInvalidated: (rootId: string, operationId: string) => Promise<void>;
  readonly onExecutionLost?: () => Promise<void>;
}

export function RenamePanel(props: RenamePanelProps) {
  const {
    rootId,
    selections,
    historyOperation,
    onCompleted,
    onResumeCompleted,
    onResumeInvalidated,
    onExecutionLost,
  } = props;
  const driver = useMemo<RenamePanelDriver>(() => {
    const wrap = (preview: RenamePreviewResult, kind: 'forward' | 'undo'): RenamePanelPreview => ({
      operationId: preview.previewId,
      entryCount: preview.entryCount,
      entries: preview.entries,
      execute: executeRenamePreview(preview).pipe(
        Effect.map((result) => ({
          operationId: result.operationId,
          completedCount: result.renamedCount,
          refresh: () => onCompleted(preview, result, kind),
        })),
      ),
      undo: Effect.suspend(() =>
        prepareRenameUndoPreview(
          { rootId, completedOperationId: preview.previewId },
          { expectedEntryCount: preview.entryCount, completedPreview: preview },
        ).pipe(Effect.map((undo) => wrap(undo, 'undo'))),
      ),
    });
    return {
      contextKey: `${rootId}\n${selections.map((selection) => `${selection.assetId}:${selection.locationKey}`).join('\n')}`,
      selectionCount: selections.length,
      refreshHint: 'Rouvrez le dossier pour actualiser les noms affichés.',
      isCurrent: () => useLibraryStore.getState().rootId === rootId,
      preview: (template) =>
        prepareRenamePreview({ rootId, template, selections: [...selections] }).pipe(
          Effect.map((preview) => wrap(preview, 'forward')),
        ),
      undo: (operationId, entryCount) =>
        prepareRenameUndoPreview(
          { rootId, completedOperationId: operationId },
          { expectedEntryCount: entryCount },
        ).pipe(Effect.map((preview) => wrap(preview, 'undo'))),
      report: (operationId) => getRenameOperationReport({ rootId, operationId }),
      prepareResume: (history) =>
        prepareRenameResume({ rootId, operationId: history.operationId, revision: history.revision }).pipe(
          Effect.map((result) => result.resumeToken),
        ),
      resume: (history, resumeToken) =>
        executeRenameResume(
          { rootId, operationId: history.operationId, revision: history.revision, resumeToken },
          history.entryCount,
        ).pipe(Effect.map((result) => ({ state: result.state, refresh: () => onResumeCompleted(result) }))),
      invalidateResume: (operationId) => onResumeInvalidated(rootId, operationId),
      executionLost: () => onExecutionLost?.() ?? Promise.resolve(),
      retryableExecution: isRetryableRenameExecutionError,
      retryableResume: isRetryableRenameResumeError,
      invalidatingResume: isInvalidatingRenameResumeError,
    };
  }, [rootId, selections, onCompleted, onResumeCompleted, onResumeInvalidated, onExecutionLost]);
  return (
    <RenamePanelView
      driver={driver}
      {...(historyOperation ? { historyOperation } : {})}
      onClose={props.onClose}
    />
  );
}
