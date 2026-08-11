import type {
  RenameExecuteRequest,
  RenameExecutionResult,
  RenamePreviewRequest,
  RenamePreviewResult,
} from '@atlas/contracts';
import { RENAME_COMMANDS, RenameExecutionResultSchema, RenamePreviewResultSchema } from '@atlas/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

const decodePreview = Schema.decodeUnknown(RenamePreviewResultSchema);
const decodeExecution = Schema.decodeUnknown(RenameExecutionResultSchema);

export function prepareRenamePreview(payload: RenamePreviewRequest) {
  if (!hasTauriRuntime()) {
    return Effect.fail(new Error('L’aperçu de renommage nécessite l’application Tauri.'));
  }
  if (payload.selections.length === 0 || payload.selections.length > 10_000) {
    return Effect.fail(new Error('Sélectionnez entre 1 et 10 000 images à renommer.'));
  }
  if (new TextEncoder().encode(payload.template).byteLength > 4_096) {
    return Effect.fail(new Error('Le modèle de renommage dépasse la limite autorisée.'));
  }
  return Effect.tryPromise({
    try: () => invoke<unknown>(RENAME_COMMANDS.preview, { payload }),
    catch: (cause) => new Error('L’aperçu ne peut pas être préparé sur les fichiers actuels.', { cause }),
  }).pipe(
    Effect.flatMap(decodePreview),
    Effect.flatMap((preview) =>
      preview.entryCount !== preview.entries.length || preview.entries.length !== payload.selections.length
        ? Effect.fail(new Error('Le nombre de fichiers de l’aperçu est incohérent.'))
        : Effect.succeed<RenamePreviewResult>(preview),
    ),
  );
}

export function executeRenamePreview(payload: RenameExecuteRequest) {
  if (!hasTauriRuntime()) {
    return Effect.fail(new Error('Le renommage nécessite l’application Tauri.'));
  }
  return Effect.tryPromise({
    try: () => invoke<unknown>(RENAME_COMMANDS.execute, { payload }),
    catch: (cause) => new Error('Le renommage n’a pas pu être terminé.', { cause }),
  }).pipe(
    Effect.flatMap(decodeExecution),
    Effect.map((result): RenameExecutionResult => result),
  );
}
