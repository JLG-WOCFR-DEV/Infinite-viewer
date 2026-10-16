import { Schema } from 'effect';

const Counter = Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER));
const Name = Schema.String.pipe(
  Schema.filter(
    (value) =>
      value.trim().length > 0 &&
      Array.from(value.trim()).length <= 200 &&
      Array.from(value).every((char) => {
        const code = char.codePointAt(0)!;
        return code > 31 && (code < 127 || code > 159);
      }),
  ),
);
export const BoardDocumentSummarySchema = Schema.Struct({
  boardId: Schema.UUID,
  name: Name,
  revision: Counter,
  deleted: Schema.Boolean,
});
export const BoardDocumentStatusSchema = Schema.Struct({
  ...BoardDocumentSummarySchema.fields,
  undoCount: Counter,
  redoCount: Counter,
  nodeCount: Schema.Number.pipe(Schema.int(), Schema.between(0, 100_000)),
});
export const BoardDocumentsPageSchema = Schema.Struct({
  documents: Schema.Array(BoardDocumentSummarySchema).pipe(Schema.maxItems(100)),
  nextAfterId: Schema.NullOr(Schema.UUID),
});
export const BoardAppendAssetSchema = Schema.Struct({
  id: Schema.UUID,
  asset_id: Schema.UUID,
  location_key: Schema.UUID,
});
export const BoardUiCommandSchema = Schema.Union(
  Schema.Struct({ CreateDocument: Schema.Struct({ name: Name }) }),
  Schema.Struct({ Rename: Schema.Struct({ name: Name }) }),
  Schema.Struct({
    AppendAssets: Schema.Struct({
      assets: Schema.Array(BoardAppendAssetSchema).pipe(
        Schema.minItems(1),
        Schema.maxItems(256),
        Schema.filter((assets) => new Set(assets.map((a) => a.id.toLowerCase())).size === assets.length),
      ),
    }),
  }),
  Schema.Literal('Undo', 'Redo'),
);
export const BoardOperationPayloadSchema = Schema.Struct({
  boardId: Schema.UUID,
  expectedRevision: Counter,
  operationId: Schema.UUID,
  command: BoardUiCommandSchema,
});
export const BoardOperationResultSchema = Schema.Struct({
  ...BoardDocumentStatusSchema.fields,
  operationId: Schema.UUID,
  committedRevision: Counter,
  replayed: Schema.Boolean,
});
export type BoardDocumentSummary = typeof BoardDocumentSummarySchema.Type;
export type BoardDocumentStatus = typeof BoardDocumentStatusSchema.Type;
export type BoardDocumentsPage = typeof BoardDocumentsPageSchema.Type;
export type BoardUiCommand = typeof BoardUiCommandSchema.Type;
export type BoardOperationPayload = typeof BoardOperationPayloadSchema.Type;
export type BoardOperationResult = typeof BoardOperationResultSchema.Type;
export const BOARD_COMMANDS = {
  list: 'library_board_documents',
  read: 'library_board_read',
  apply: 'library_board_apply',
} as const;
