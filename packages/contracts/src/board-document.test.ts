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

it('accepts a complete ordered source selection without requiring loaded asset data', () => {
  const decode = Schema.decodeUnknownSync(BoardOperationPayloadSchema);
  const ids = Array.from(
    { length: 50_000 },
    (_, i) => `d0000000-0000-4000-8000-${(i + 1).toString().padStart(12, '0')}`,
  );
  const base = { boardId: id, operationId: id, expectedRevision: 1 };
  for (const source of [
    { kind: 'library', rootId: id, locationIds: ids },
    {
      kind: 'query',
      queryId: id,
      expectedRevision: 4,
      filter: { minimumRating: null, favoriteOnly: false, label: null },
      sort: { field: 'name', direction: 'asc' },
      itemIds: ids,
    },
  ]) {
    const command = { AppendSourceSelection: { source } };
    expect(decode({ ...base, command }).command).toEqual(command);
  }
  for (const locationIds of [
    [],
    [id, id.toUpperCase()],
    ['00000000-0000-0000-0000-000000000000'],
    [...ids, 'd0000000-0000-4000-8000-999999999999'],
  ]) {
    expect(() =>
      decode({
        ...base,
        command: {
          AppendSourceSelection: {
            source: { kind: 'library', rootId: id, locationIds },
          },
        },
      }),
    ).toThrow(/./);
  }
});
