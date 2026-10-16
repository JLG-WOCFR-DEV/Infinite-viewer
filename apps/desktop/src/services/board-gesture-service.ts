import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import {
  BoardGestureContextSchema,
  BoardGesturePayloadSchema,
  BoardGestureResultSchema,
  type BoardGesturePayload,
  type BoardGestureResult,
  type BoardGestureContext,
  type ViewportBoardContext,
} from '@infinite-viewer/contracts';
export async function readBoardGestureContext(
  boardContext: ViewportBoardContext,
): Promise<BoardGestureContext> {
  return Effect.runPromise(
    Effect.gen(function* () {
      const raw = yield* Effect.tryPromise({
        try: () => invoke<unknown>('viewport_board_gesture_context', { boardContext }),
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
  return Effect.runPromise(
    Effect.gen(function* () {
      const request = yield* Schema.decodeUnknown(BoardGesturePayloadSchema)(payload);
      const raw = yield* Effect.tryPromise({
        try: () => invoke<unknown>('viewport_board_gesture', { payload: request }),
        catch: (cause) => new Error('Le déplacement du moodboard n’a pas pu être confirmé.', { cause }),
      });
      const result = yield* Schema.decodeUnknown(BoardGestureResultSchema)(raw);
      if (
        result.document &&
        (result.document.boardId.toLowerCase() !== request.context.boardId.toLowerCase() ||
          result.document.operationId.toLowerCase() !== request.interactionId.toLowerCase())
      )
        return yield* Effect.fail(new Error('Le reçu concerne un autre déplacement.'));
      if (
        result.selection &&
        (!result.document ||
          result.selection.boardId.toLowerCase() !== result.document.boardId.toLowerCase() ||
          result.selection.revision !== result.document.revision)
      )
        return yield* Effect.fail(new Error('La sélection du reçu concerne une autre révision.'));
      return result;
    }),
  );
}
