import { Schema } from 'effect';
import { BoardOperationResultSchema } from './board-document';
import { ViewportBoardSelectionResultSchema } from './viewport';
const Counter = Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER));
export const BoardGestureContextSchema = Schema.Struct({
  boardId: Schema.UUID,
  revision: Counter,
  scopeGeneration: Counter,
});
export type BoardGestureContext = typeof BoardGestureContextSchema.Type;
export const BoardGestureActionSchema = Schema.Union(
  Schema.Struct({
    type: Schema.Literal('begin'),
    x: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
    y: Schema.Number.pipe(Schema.finite(), Schema.nonNegative()),
    pan: Schema.Boolean,
    selectionMode: Schema.optional(Schema.Literal('replace', 'add', 'toggle')),
  }),
  Schema.Struct({
    type: Schema.Literal('update'),
    x: Schema.Number.pipe(Schema.finite()),
    y: Schema.Number.pipe(Schema.finite()),
    dtMs: Schema.Number.pipe(Schema.finite(), Schema.between(0, 50)),
  }),
  Schema.Struct({ type: Schema.Literal('end', 'cancel') }),
);
export type BoardGestureAction = typeof BoardGestureActionSchema.Type;
export const BoardGesturePayloadSchema = Schema.Struct({
  context: BoardGestureContextSchema,
  interactionId: Schema.UUID,
  action: BoardGestureActionSchema,
});
export type BoardGesturePayload = typeof BoardGesturePayloadSchema.Type;
export const BoardGestureResultSchema = Schema.Struct({
  active: Schema.Boolean,
  document: Schema.NullOr(BoardOperationResultSchema),
  selection: Schema.optional(ViewportBoardSelectionResultSchema),
});
export type BoardGestureResult = typeof BoardGestureResultSchema.Type;

export const BoardSizePayloadSchema = Schema.Struct({
  context: BoardGestureContextSchema,
  interactionId: Schema.UUID,
  direction: Schema.Literal('grow', 'shrink'),
});
export type BoardSizePayload = typeof BoardSizePayloadSchema.Type;
