import {
  TRASH_HISTORY_COMMANDS,
  TrashHistoryPageSchema,
  TrashHistoryActionRequestSchema,
  TrashHistoryActionResultSchema,
  type TrashHistoryAction,
  type TrashHistoryPage,
} from '@infinite-viewer/contracts';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import { isE2EMode } from '../e2e-mode';
export const EMPTY_TRASH_HISTORY: TrashHistoryPage = {
  supported: false,
  entries: [],
  nextCursor: null,
  total: 0,
  pending: 0,
  active: 0,
  capacity: 1024,
  terminalCapacity: 256,
};
let adapter: {
  read: (cursor: string | null) => Promise<unknown>;
  apply: (operationId: string, action: TrashHistoryAction) => Promise<unknown>;
} | null = null;
export function setTrashHistoryE2EAdapter(value: typeof adapter) {
  if (
    isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    adapter = value;
}
export function readTrashHistory(cursor: string | null = null) {
  return Effect.runPromise(
    Effect.tryPromise({
      try: () =>
        isTauri()
          ? invoke<unknown>(TRASH_HISTORY_COMMANDS.read, { payload: { cursor } })
          : (adapter?.read(cursor) ?? Promise.resolve(EMPTY_TRASH_HISTORY)),
      catch: (cause) =>
        new Error('L’historique n’a pas pu être chargé. Actualisez pour réessayer.', { cause }),
    }).pipe(Effect.flatMap(Schema.decodeUnknown(TrashHistoryPageSchema))),
  );
}
export function applyTrashHistoryAction(operationId: string, action: TrashHistoryAction) {
  return Effect.runPromise(
    Schema.decodeUnknown(TrashHistoryActionRequestSchema)({ operationId, action }).pipe(
      Effect.flatMap((payload) =>
        Effect.tryPromise({
          try: () =>
            isTauri()
              ? invoke<unknown>(TRASH_HISTORY_COMMANDS.apply, { payload })
              : (adapter?.apply(operationId, action) ??
                Promise.reject(new Error('Cette action nécessite l’application de bureau.'))),
          catch: (cause) =>
            new Error(
              'L’action n’a pas pu être terminée. Vérifiez le fichier et son dossier, puis réessayez.',
              { cause },
            ),
        }),
      ),
      Effect.flatMap(Schema.decodeUnknown(TrashHistoryActionResultSchema)),
    ),
  );
}
