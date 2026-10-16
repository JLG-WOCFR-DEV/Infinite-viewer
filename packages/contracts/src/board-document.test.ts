import { expect, it } from 'vitest';
import { Schema } from 'effect';
import { BoardOperationPayloadSchema, BoardDocumentStatusSchema } from './board-document';
const id = 'd0000000-0000-4000-8000-000000000001';
it('validates document identity, native command tags, Unicode names and bounded append references', () => {
  const decode = Schema.decodeUnknownSync(BoardOperationPayloadSchema);
  const base = { boardId: id, operationId: id, expectedRevision: 0 };
  expect(decode({ ...base, command: { CreateDocument: { name: 'Été 中文' } } }).boardId).toBe(id);
  expect(() => decode({ ...base, command: { CreateDocument: { name: 'bad\nname' } } })).toThrow(/./);
  expect(() => decode({ ...base, command: { AppendAssets: { assets: [] } } })).toThrow(/./);
  const asset = { id, asset_id: id, location_key: id };
  expect(() => decode({ ...base, command: { AppendAssets: { assets: [asset, asset] } } })).toThrow(/./);
  expect(() => decode({ ...base, expectedRevision: Infinity, command: 'Undo' })).toThrow(/./);
  expect(() =>
    Schema.decodeUnknownSync(BoardDocumentStatusSchema)({
      boardId: id,
      name: 'Board',
      revision: 0,
      deleted: false,
      undoCount: 0,
      redoCount: 0,
      nodeCount: 100_001,
    }),
  ).toThrow(/./);
});
