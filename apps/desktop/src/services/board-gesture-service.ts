import { invoke } from '@tauri-apps/api/core';
import { Effect, Either, Schema } from 'effect';
import { decodeCheckpointBlockage } from './board-document-service';
import { isE2EMode } from '../e2e-mode';
import {
  BoardGestureContextSchema,
  BoardGesturePayloadSchema,
  BoardGestureResultSchema,
  type BoardGesturePayload,
  type BoardGestureResult,
  type BoardGestureContext,
  type ViewportBoardContext,
} from '@infinite-viewer/contracts';
type GestureAdapter = (command: string, args: Record<string, unknown>) => Promise<unknown>;
let e2eAdapter: GestureAdapter | null = null;
export function installBoardGestureE2EAdapter(adapter: GestureAdapter) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Gesture fixtures require an E2E build.');
  e2eAdapter = adapter;
}
const call = (command: string, args: Record<string, unknown>) =>
  e2eAdapter && typeof window !== 'undefined' && window.__TAURI_INTERNALS__ === undefined
    ? e2eAdapter(command, args)
    : invoke<unknown>(command, args);
export async function readBoardGestureContext(
  boardContext: ViewportBoardContext,
): Promise<BoardGestureContext> {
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
export async function applyBoardGesture(payload: BoardGesturePayload): Promise<BoardGestureResult> {
  const answer = await Effect.runPromise(
    Effect.either(
      Effect.gen(function* () {
        const request = yield* Schema.decodeUnknown(BoardGesturePayloadSchema)(payload);
        const raw = yield* Effect.tryPromise({
          try: () => call('viewport_board_gesture', { payload: request }),
          catch: (cause) =>
            decodeCheckpointBlockage(cause, request.context.boardId, request.interactionId) ??
            new Error('Le déplacement du moodboard n’a pas pu être confirmé.', { cause }),
        });
        const result = yield* Schema.decodeUnknown(BoardGestureResultSchema)(raw);
        if (
          result.document &&
          (result.document.boardId.toLowerCase() !== request.context.boardId.toLowerCase() ||
            result.document.operationId.toLowerCase() !== request.interactionId.toLowerCase())
        )
          return yield* Effect.fail(new Error('Le reçu concerne un autre déplacement.'));
        const selectionContext = result.document ?? request.context;
        if (
          result.selection &&
          (request.action.type !== 'end' ||
            result.active ||
            result.selection.boardId.toLowerCase() !== selectionContext.boardId.toLowerCase() ||
            result.selection.revision !== selectionContext.revision)
        )
          return yield* Effect.fail(new Error('La sélection du reçu concerne une autre révision.'));
        return result;
      }),
    ),
  );
  if (Either.isLeft(answer)) throw answer.left;
  return answer.right;
}
