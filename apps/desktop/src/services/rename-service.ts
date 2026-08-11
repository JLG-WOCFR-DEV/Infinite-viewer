import type {
  RenameExecutionResult,
  RenamePreviewRequest,
  RenamePreviewResult,
  RenameUndoPreviewRequest,
} from '@atlas/contracts';
import { RENAME_COMMANDS, RenameExecutionResultSchema, RenamePreviewResultSchema } from '@atlas/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

const decodePreview = Schema.decodeUnknown(RenamePreviewResultSchema);
const decodeExecution = Schema.decodeUnknown(RenameExecutionResultSchema);

interface RenameServiceE2EAdapter {
  readonly preview: (payload: RenamePreviewRequest) => Promise<unknown>;
  readonly undoPreview: (payload: RenameUndoPreviewRequest) => Promise<unknown>;
  readonly execute: (preview: RenamePreviewResult) => Promise<unknown>;
}

let e2eAdapter: RenameServiceE2EAdapter | null = null;

type RenameExecutionErrorCode =
  | 'expiredPreview'
  | 'indeterminate'
  | 'manualAttention'
  | 'stalePreview'
  | 'unavailable';

export class RenameExecutionServiceError extends Error {
  readonly code: RenameExecutionErrorCode;
  readonly retryable: boolean;

  constructor(code: RenameExecutionErrorCode, message: string, cause?: unknown) {
    super(message, cause === undefined ? undefined : { cause });
    this.name = 'RenameExecutionServiceError';
    this.code = code;
    this.retryable = code === 'indeterminate' || code === 'unavailable';
  }
}

function normalizeExecutionFailure(cause: unknown): RenameExecutionServiceError {
  if (cause instanceof RenameExecutionServiceError) return cause;
  if (
    isUnknownRecord(cause) &&
    isRenameExecutionErrorCode(cause['code']) &&
    typeof cause['message'] === 'string'
  ) {
    return new RenameExecutionServiceError(cause['code'], cause['message'], cause);
  }
  return new RenameExecutionServiceError(
    'indeterminate',
    'La réponse du renommage a été perdue. La reprise avec le même aperçu reste disponible.',
    cause,
  );
}

function isUnknownRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isRenameExecutionErrorCode(value: unknown): value is RenameExecutionErrorCode {
  return (
    value === 'expiredPreview' ||
    value === 'indeterminate' ||
    value === 'manualAttention' ||
    value === 'stalePreview' ||
    value === 'unavailable'
  );
}

export function isRetryableRenameExecutionError(cause: unknown): boolean {
  return cause instanceof RenameExecutionServiceError && cause.retryable;
}

export function installRenameServiceE2EAdapter(adapter: RenameServiceE2EAdapter | null): void {
  if (import.meta.env.MODE !== 'e2e' && import.meta.env['VITE_ATLAS_E2E'] !== '1') {
    throw new Error('The rename test adapter is only available in an E2E build.');
  }
  e2eAdapter = adapter;
}

export function prepareRenamePreview(payload: RenamePreviewRequest) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('L’aperçu de renommage nécessite l’application Tauri.'));
  }
  if (payload.selections.length === 0 || payload.selections.length > 10_000) {
    return Effect.fail(new Error('Sélectionnez entre 1 et 10 000 images à renommer.'));
  }
  if (new TextEncoder().encode(payload.template).byteLength > 4_096) {
    return Effect.fail(new Error('Le modèle de renommage dépasse la limite autorisée.'));
  }
  const requestedSelections = new Map(
    payload.selections.map((selection) => [`${selection.assetId}:${selection.locationKey}`, selection]),
  );
  if (requestedSelections.size !== payload.selections.length) {
    return Effect.fail(new Error('La sélection de renommage contient un emplacement en double.'));
  }
  return Effect.tryPromise({
    try: () =>
      e2eAdapter ? e2eAdapter.preview(payload) : invoke<unknown>(RENAME_COMMANDS.preview, { payload }),
    catch: (cause) => new Error('L’aperçu ne peut pas être préparé sur les fichiers actuels.', { cause }),
  }).pipe(
    Effect.flatMap(decodePreview),
    Effect.flatMap((preview) => {
      const returnedSelections = new Set(
        preview.entries.map((entry) => `${entry.assetId}:${entry.locationKey}`),
      );
      if (
        preview.entryCount !== preview.entries.length ||
        preview.entries.length !== requestedSelections.size ||
        returnedSelections.size !== preview.entries.length ||
        [...requestedSelections.keys()].some((selection) => !returnedSelections.has(selection))
      ) {
        return Effect.fail(new Error('Les fichiers de l’aperçu ne correspondent pas à la sélection.'));
      }
      return Effect.succeed<RenamePreviewResult>(preview);
    }),
  );
}

export function prepareRenameUndoPreview(
  payload: RenameUndoPreviewRequest,
  completedPreview: RenamePreviewResult,
) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('Le rétablissement des noms nécessite l’application Tauri.'));
  }
  if (payload.completedOperationId !== completedPreview.previewId) {
    return Effect.fail(new Error('L’opération terminée ne correspond pas à l’aperçu affiché.'));
  }
  const completedEntries = new Map(
    completedPreview.entries.map((entry) => [`${entry.assetId}:${entry.locationKey}`, entry]),
  );
  if (completedEntries.size !== completedPreview.entries.length) {
    return Effect.fail(new Error('L’aperçu terminé contient un emplacement en double.'));
  }
  return Effect.tryPromise({
    try: () =>
      e2eAdapter
        ? e2eAdapter.undoPreview(payload)
        : invoke<unknown>(RENAME_COMMANDS.undoPreview, { payload }),
    catch: (cause) =>
      new Error('L’aperçu de rétablissement ne peut pas être préparé sur les fichiers actuels.', {
        cause,
      }),
  }).pipe(
    Effect.flatMap(decodePreview),
    Effect.flatMap((preview) => {
      const returnedSelections = new Set(
        preview.entries.map((entry) => `${entry.assetId}:${entry.locationKey}`),
      );
      const namesAreReversed = preview.entries.every((entry) => {
        const completed = completedEntries.get(`${entry.assetId}:${entry.locationKey}`);
        return completed?.sourceName === entry.targetName && completed.targetName === entry.sourceName;
      });
      if (
        preview.entryCount !== preview.entries.length ||
        preview.entries.length !== completedPreview.entryCount ||
        returnedSelections.size !== preview.entries.length ||
        [...completedEntries.keys()].some((selection) => !returnedSelections.has(selection)) ||
        !namesAreReversed
      ) {
        return Effect.fail(
          new Error('Les fichiers de l’aperçu de rétablissement ne correspondent pas au renommage terminé.'),
        );
      }
      return Effect.succeed<RenamePreviewResult>(preview);
    }),
  );
}

export function executeRenamePreview(preview: RenamePreviewResult) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('Le renommage nécessite l’application Tauri.'));
  }
  const executeOnce = async (): Promise<unknown> => {
    try {
      return await (e2eAdapter
        ? e2eAdapter.execute(preview)
        : invoke<unknown>(RENAME_COMMANDS.execute, {
            payload: { previewId: preview.previewId, planHash: preview.planHash },
          }));
    } catch (cause: unknown) {
      throw normalizeExecutionFailure(cause);
    }
  };
  return Effect.tryPromise({
    try: async () => {
      try {
        return await executeOnce();
      } catch (cause: unknown) {
        const failure = normalizeExecutionFailure(cause);
        if (!failure.retryable) throw failure;
        return executeOnce();
      }
    },
    catch: normalizeExecutionFailure,
  }).pipe(
    Effect.flatMap(decodeExecution),
    Effect.flatMap((result) => {
      if (result.operationId !== preview.previewId || result.renamedCount > preview.entryCount) {
        return Effect.fail(new Error('Le résultat du renommage ne correspond pas à l’aperçu confirmé.'));
      }
      return Effect.succeed<RenameExecutionResult>(result);
    }),
  );
}
