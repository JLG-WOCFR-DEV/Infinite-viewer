import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';
import {
  SourceQueryRenamePreviewRequestSchema,
  SourceQueryRenamePreviewResultSchema,
  SourceQueryRenameExecuteRequestSchema,
  SourceQueryRenameMutationResultSchema,
  SourceQueryRenameResumePrepareResultSchema,
} from './source-query-rename-mutation';

const id = (suffix: number) => `00000000-0000-4000-8000-${String(suffix).padStart(12, '0')}`;
const strict = { onExcessProperty: 'error' } as const;
const request = {
  queryId: id(1),
  expectedRevision: '4',
  itemIds: [id(2), id(3)],
  template: 'after.{ext}',
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'asc' },
};
const entry = {
  rootId: id(7),
  assetId: id(8),
  locationKey: id(9),
  sourceName: 'before.png',
  targetName: 'after.png',
};
const preview = {
  queryId: id(1),
  expectedRevision: '4',
  operationId: id(5),
  previewToken: id(6),
  planHash: 'a'.repeat(64),
  analysisHash: 'b'.repeat(64),
  entryCount: 2,
  entries: [entry, { ...entry, rootId: id(10), locationKey: id(11) }],
};

describe('aggregate mutation contracts', () => {
  it('bounds the complete display selection without accepting legacy roots or duplicate identities', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenamePreviewRequestSchema, strict);
    expect(decode(request).itemIds).toHaveLength(2);
    for (const invalid of [
      { ...request, rootId: id(1) },
      { ...request, itemIds: [id(2), id(2).toUpperCase()] },
      { ...request, expectedRevision: '04' },
      { ...request, expectedRevision: '9223372036854775808' },
      { ...request, itemIds: [] },
    ])
      expect(() => decode(invalid)).toThrow(/Expected|[Pp]redicate|unexpected/);
  });

  it('allows distinct locations of one asset and requires exact row counts and separate opaque tokens', () => {
    const decode = Schema.decodeUnknownSync(SourceQueryRenamePreviewResultSchema, strict);
    expect(decode(preview).entries).toHaveLength(2);
    for (const invalid of [
      { ...preview, rootId: id(7) },
      { ...preview, entryCount: 1 },
      { ...preview, entries: [entry, entry] },
      { ...preview, previewToken: preview.operationId },
      { ...preview, planHash: 'A'.repeat(64) },
    ])
      expect(() => decode(invalid)).toThrow(/Expected|[Pp]redicate|unexpected/);
  });

  it('keeps query confirmations and resume tokens distinct from root DTOs and partial mutation states', () => {
    const execute = Schema.decodeUnknownSync(SourceQueryRenameExecuteRequestSchema, strict);
    expect(
      execute({
        queryId: id(1),
        expectedRevision: '4',
        operationId: id(5),
        previewToken: id(6),
        planHash: 'a'.repeat(64),
      }).operationId,
    ).toBe(id(5));
    expect(() => execute({ previewId: id(5), planHash: 'a'.repeat(64) })).toThrow(
      /Expected|[Pp]redicate|unexpected/,
    );
    const result = Schema.decodeUnknownSync(SourceQueryRenameMutationResultSchema, strict);
    expect(() =>
      result({ queryId: id(1), operationId: id(5), revision: '8', state: 'publishing', entryCount: 2 }),
    ).toThrow(/Expected|[Pp]redicate|unexpected/);
    const resume = Schema.decodeUnknownSync(SourceQueryRenameResumePrepareResultSchema, strict);
    expect(() =>
      resume({
        queryId: id(1),
        operationId: id(5),
        revision: '8',
        resumeToken: id(6),
        planHash: 'a'.repeat(64),
      }),
    ).toThrow(/Expected|[Pp]redicate|unexpected/);
  });
});
