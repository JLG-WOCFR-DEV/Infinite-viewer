import { it, expect } from 'vitest';
import { Schema } from 'effect';
import { BoardGesturePayloadSchema, BoardGestureResultSchema, BoardSizePayloadSchema } from './board-gesture';
const base = {
  context: { boardId: 'd0000000-0000-4000-8000-000000000001', revision: 2, scopeGeneration: 4 },
  interactionId: 'd0000000-0000-4000-8000-000000000002',
};
it('bounds semantic pointer payloads and permits captured moves outside the viewport', () => {
  const decode = Schema.decodeUnknownSync(BoardGesturePayloadSchema);
  expect(decode({ ...base, action: { type: 'update', x: -20, y: 500, dtMs: 16 } }).action.type).toBe(
    'update',
  );
  expect(() => decode({ ...base, action: { type: 'begin', x: -1, y: 0, pan: false } })).toThrow(/Expected/);
  expect(() => decode({ ...base, action: { type: 'update', x: Infinity, y: 0, dtMs: 16 } })).toThrow(
    /Expected/,
  );
  expect(() => decode({ ...base, action: { type: 'update', x: 0, y: 0, dtMs: 100 } })).toThrow(/Expected/);
});
it('accepts metadata-only end replies without rectangles or camera fields', () => {
  expect(Schema.decodeUnknownSync(BoardGestureResultSchema)({ active: false, document: null })).toEqual({
    active: false,
    document: null,
  });
});

it('allows only semantic size directions with an explicit native scope', () => {
  const requestBase = { ...base };
  expect(
    Schema.decodeUnknownSync(BoardSizePayloadSchema)({ ...requestBase, direction: 'grow' }).direction,
  ).toBe('grow');
  expect(() =>
    Schema.decodeUnknownSync(BoardSizePayloadSchema)({
      ...requestBase,
      direction: 'arbitrary',
      anchor: [0, 0],
      factor: 2,
    }),
  ).toThrow(/direction/);
});
