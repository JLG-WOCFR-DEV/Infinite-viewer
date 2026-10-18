import { invoke } from '@tauri-apps/api/core';
import { Effect, Either, Schema } from 'effect';
import { decodeCheckpointBlockage } from './board-document-service';
import {
  BoardSizePayloadSchema,
  BoardGestureContextSchema,
  BoardGestureResultSchema,
  type BoardSizePayload,
  type ViewportBoardContext,
} from '@infinite-viewer/contracts';
import { readBoardGestureContext } from './board-gesture-service';
import { isE2EMode } from '../e2e-mode';
export interface BoardSizeAdapter {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
}
let adapter: BoardSizeAdapter | null = null;
const native = () => typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
export function installBoardSizeE2EAdapter(value: BoardSizeAdapter) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Size fixtures require an E2E build.');
  adapter = value;
}
const call = (command: string, args: Record<string, unknown>) =>
  native()
    ? invoke<unknown>(command, args)
    : adapter
      ? adapter.invoke(command, args)
      : Promise.reject(new Error('Le redimensionnement nécessite l’application native.'));
export async function readBoardSizeContext(boardContext: ViewportBoardContext) {
  if (native()) return readBoardGestureContext(boardContext);
  return Effect.runPromise(
    Effect.gen(function* () {
      const raw = yield* Effect.tryPromise({
        try: () => call('viewport_board_gesture_context', { boardContext }),
        catch: (cause) => new Error('La portée du moodboard est indisponible.', { cause }),
      });
      const context = yield* Schema.decodeUnknown(BoardGestureContextSchema)(raw);
      if (
        context.boardId.toLowerCase() !== boardContext.boardId.toLowerCase() ||
        context.revision !== boardContext.revision
      )
        return yield* Effect.fail(new Error('La portée du moodboard a changé.'));
      return context;
    }),
  );
}
export async function resizeBoardSelection(payload: BoardSizePayload) {
  const answer = await Effect.runPromise(
    Effect.either(
      Effect.gen(function* () {
        const request = yield* Schema.decodeUnknown(BoardSizePayloadSchema)(payload);
        const raw = yield* Effect.tryPromise({
          try: () => call('viewport_board_scale_selected', { payload: request }),
          catch: (cause) =>
            decodeCheckpointBlockage(cause, request.context.boardId, request.interactionId) ??
            new Error('Le redimensionnement n’a pas pu être confirmé.', { cause }),
        });
        const result = yield* Schema.decodeUnknown(BoardGestureResultSchema)(raw);
        if (
          !result.document ||
          result.document.boardId.toLowerCase() !== request.context.boardId.toLowerCase() ||
          result.document.operationId.toLowerCase() !== request.interactionId.toLowerCase()
        )
          return yield* Effect.fail(new Error('Le reçu concerne une autre transformation.'));
        if (
          result.selection &&
          (!result.document ||
            result.selection.boardId.toLowerCase() !== result.document.boardId.toLowerCase() ||
            result.selection.revision !== result.document.revision)
        )
          return yield* Effect.fail(new Error('La sélection du reçu concerne une autre révision.'));
        return result;
      }),
    ),
  );
  if (Either.isLeft(answer)) throw answer.left;
  return answer.right;
}
export async function cancelBoardSize(payload: BoardSizePayload): Promise<void> {
  const request = Schema.decodeUnknownSync(BoardSizePayloadSchema)(payload);
  await Effect.runPromise(
    Effect.tryPromise({
      try: () =>
        call('viewport_board_gesture', {
          payload: {
            context: request.context,
            interactionId: request.interactionId,
            action: { type: 'cancel' },
          },
        }),
      catch: (cause) => new Error('La réponse du redimensionnement n’a pas pu être abandonnée.', { cause }),
    }),
  );
}
