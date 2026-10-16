import { Schema } from 'effect';
import { expect, it } from 'vitest';
import { TrashHistoryEntrySchema, TrashHistoryPageSchema } from './trash-history';
const entry = {
  operationId: '00000000-0000-4000-8000-000000000001',
  fileName: 'photo.png',
  state: 'trashed',
  failureCode: null,
  updatedAtMs: 0,
};
it('decodes a redacted basename without retaining extra private evidence', () => {
  expect(
    Schema.decodeUnknownSync(TrashHistoryEntrySchema)({
      ...entry,
      originalPath: '/private/owned/photo.png',
      bookmark: [1],
    }),
  ).toEqual(entry);
});
it('rejects unbounded pages and negative counters', () => {
  const page = {
    supported: true,
    entries: [entry],
    nextCursor: null,
    total: 1,
    pending: 0,
    active: 1,
    capacity: 1024,
    terminalCapacity: 256,
  };
  expect(Schema.decodeUnknownSync(TrashHistoryPageSchema)(page)).toEqual(page);
  expect(() =>
    Schema.decodeUnknownSync(TrashHistoryPageSchema)({
      ...page,
      entries: Array.from({ length: 21 }, () => ({ ...entry })),
    }),
  ).toThrow(/./);
  expect(() => Schema.decodeUnknownSync(TrashHistoryPageSchema)({ ...page, pending: -1 })).toThrow(/./);
});
