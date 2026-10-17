import { Schema } from 'effect';

export const MAX_BOARD_NOTE_BYTES = 8_192;
const Id = Schema.UUID.pipe(Schema.filter((id) => id !== '00000000-0000-0000-0000-000000000000'));
const encoder = new TextEncoder();
/** Matches Rust's UTF-8 byte limit and control-character policy; text is never trimmed. */
export const BoardNoteTextSchema = Schema.String.pipe(
  Schema.filter(
    (text) =>
      text.length <= MAX_BOARD_NOTE_BYTES &&
      encoder.encode(text).length <= MAX_BOARD_NOTE_BYTES &&
      Array.from(text).every((character) => {
        const code = character.codePointAt(0)!;
        return (
          (code === 9 || code === 10 || code === 13 || (code > 31 && (code < 127 || code > 159))) &&
          (code < 0xd800 || code > 0xdfff)
        );
      }),
  ),
);
const Coordinate = Schema.Number.pipe(Schema.finite(), Schema.between(-1_000_000_000, 1_000_000_000));
const Dimension = Schema.Number.pipe(Schema.finite(), Schema.positive(), Schema.lessThanOrEqualTo(1_000_000));
/** A placement captured by the native host once, never calculated from a React camera. */
export const BoardNoteTransformSchema = Schema.Struct({
  rect: Schema.Struct({ x: Coordinate, y: Coordinate, width: Dimension, height: Dimension }),
  rotation_degrees: Schema.Number.pipe(Schema.finite(), Schema.between(-360_000, 360_000)),
  crop: Schema.Null,
});
export const BoardNoteMutationSchema = Schema.Union(
  Schema.Struct({
    AddNote: Schema.Struct({
      id: Id,
      text: BoardNoteTextSchema,
      parent: Schema.NullOr(Id),
      transform: BoardNoteTransformSchema,
    }),
  }),
  Schema.Struct({ SetNote: Schema.Struct({ id: Id, text: BoardNoteTextSchema }) }),
);
/** The note editor changes one note per history entry, using the existing native command. */
export const BoardNoteCommandSchema = Schema.Struct({
  EditNodes: Schema.Struct({ mutations: Schema.Tuple(BoardNoteMutationSchema) }),
});
export type BoardNoteCommand = typeof BoardNoteCommandSchema.Type;
const Revision = Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER));
export const BoardNoteReadSchema = Schema.Struct({ boardId: Id, revision: Revision, nodeId: Id });
export const BoardNoteSnapshotSchema = Schema.Struct({
  ...BoardNoteReadSchema.fields,
  text: Schema.NullOr(BoardNoteTextSchema),
});
export const BoardNotePlacementSchema = Schema.Struct({
  boardId: Id,
  revision: Revision,
  transform: BoardNoteTransformSchema,
});
export type BoardNoteRead = typeof BoardNoteReadSchema.Type;
export type BoardNoteSnapshot = typeof BoardNoteSnapshotSchema.Type;
export type BoardNotePlacement = typeof BoardNotePlacementSchema.Type;
