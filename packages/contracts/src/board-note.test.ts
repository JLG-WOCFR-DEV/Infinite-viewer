import { expect, it } from 'vitest';
import { Schema } from 'effect';
import { BoardNoteCommandSchema, BoardNoteTextSchema, MAX_BOARD_NOTE_BYTES } from './board-note';
import { BoardOperationPayloadSchema } from './board-document';

const id = 'd0000000-0000-4000-8000-000000000001';
const transform = {
  rect: { x: -120, y: 40, width: 320, height: 220 },
  rotation_degrees: 15,
  crop: null,
};
const decode = Schema.decodeUnknownSync(BoardNoteCommandSchema);
const add = (text: string, placement = transform) => ({
  EditNodes: { mutations: [{ AddNote: { id, text, parent: null, transform: placement } }] },
});

it('preserves empty text, Unicode, whitespace and the exact UTF-8 boundary', () => {
  const text = Schema.decodeUnknownSync(BoardNoteTextSchema);
  for (const value of ['', '  中文\r\nÉté\t🙂  ', 'a'.repeat(MAX_BOARD_NOTE_BYTES), '🙂'.repeat(2_048)])
    expect(text(value)).toBe(value);
  expect(() => text('🙂'.repeat(2_048) + 'a')).toThrow(/./);
  expect(() => text('é'.repeat(4_097))).toThrow(/./);
  for (const value of ['\u0000', '\u000b', '\u007f', '\u009f', '\ud800', '\udfff'])
    expect(() => text(value)).toThrow(/./);
});

it('uses the existing native AddNote and SetNote tags in a single operation', () => {
  for (const command of [add('Référence'), { EditNodes: { mutations: [{ SetNote: { id, text: '' } }] } }]) {
    expect(decode(command)).toEqual(command);
    expect(
      Schema.decodeUnknownSync(BoardOperationPayloadSchema)({
        boardId: id,
        operationId: id,
        expectedRevision: 3,
        command,
      }).command,
    ).toEqual(command);
  }
  for (const mutations of [
    [],
    [{ SetNote: { id, text: 'a' } }, { SetNote: { id, text: 'b' } }],
    [{ Remove: { id } }],
  ])
    expect(() => decode({ EditNodes: { mutations } })).toThrow(/./);
  expect(() =>
    decode({
      EditNodes: { mutations: [{ SetNote: { id: '00000000-0000-0000-0000-000000000000', text: '' } }] },
    }),
  ).toThrow(/./);
});

it('rejects non-finite, empty, out-of-bounds or cropped note placements before IPC', () => {
  for (const rect of [
    { ...transform.rect, x: Infinity },
    { ...transform.rect, y: -1_000_000_001 },
    { ...transform.rect, width: 0 },
    { ...transform.rect, height: 1_000_001 },
    { ...transform.rect, height: NaN },
  ])
    expect(() => decode(add('Note', { ...transform, rect }))).toThrow(/./);
  for (const rotation_degrees of [NaN, Infinity, 360_001])
    expect(() => decode(add('Note', { ...transform, rotation_degrees }))).toThrow(/./);
  const command = add('Note');
  expect(() =>
    decode({
      EditNodes: {
        mutations: [
          {
            AddNote: {
              ...command.EditNodes.mutations[0]!.AddNote,
              transform: { ...transform, crop: [0, 0, 1, 1] },
            },
          },
        ],
      },
    }),
  ).toThrow(/./);
});
