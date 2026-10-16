import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  ChosenSourcesSchema,
  SourceQueryMembershipSchema,
  SourceQuerySchema,
  SourceQueryPageSchema,
  SourceQueryPageRequestSchema,
  SourceQueryItemsSchema,
  SourceQueryItemsRequestSchema,
  SourceFolderIntakeSchema,
  SourceIntakeNoticeSchema,
  SourceQuerySearchPageSchema,
  SourceQuerySearchRequestSchema,
  SourceQuerySelectionRequestSchema,
  SourceQuerySelectionSchema,
  SourceQueryResumeSchema,
} from './source-query';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ROOT = '00000000-0000-4000-8000-000000000002';
const ASSET = '00000000-0000-4000-8000-000000000003';
const LOCATION = '00000000-0000-4000-8000-000000000004';
const ITEM = '00000000-0000-4000-8000-000000000005';
const item = {
  itemId: ITEM,
  asset: {
    assetId: ASSET,
    rootId: ROOT,
    locationKey: LOCATION,
    layoutIndex: 2,
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 8,
    height: 8,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  },
};
const page = { queryId: QUERY, revision: 7, offset: 2, total: 3, catalogTotal: 5, items: [item] };

describe('source query contracts', () => {
  it('validates nonconsecutive global search ordinals and bounded UTF-8 input', () => {
    const search = {
      queryId: QUERY,
      revision: 7,
      query: 'image',
      offset: 0,
      total: 1,
      contextTotal: 20,
      catalogTotal: 30,
      items: [{ ...item, asset: { ...item.asset, layoutIndex: 19 } }],
    };
    expect(Schema.decodeUnknownSync(SourceQuerySearchPageSchema)(search)).toEqual(search);
    expect(() =>
      Schema.decodeUnknownSync(SourceQuerySearchPageSchema)({ ...search, contextTotal: 19 }),
    ).toThrow(/Expected/u);
    expect(() =>
      Schema.decodeUnknownSync(SourceQuerySearchPageSchema)({
        ...search,
        items: [search.items[0], search.items[0]],
      }),
    ).toThrow(/Expected/u);
    const request = {
      queryId: QUERY,
      expectedRevision: 7,
      query: 'image',
      offset: 0,
      limit: 40,
      filter: { minimumRating: null, favoriteOnly: false, label: null },
      sort: { field: 'name', direction: 'asc' },
    };
    expect(Schema.decodeUnknownSync(SourceQuerySearchRequestSchema)(request)).toEqual(request);
    for (const query of [' ', 'x', 'é'.repeat(257)]) {
      expect(() => Schema.decodeUnknownSync(SourceQuerySearchRequestSchema)({ ...request, query })).toThrow(
        /Expected/u,
      );
    }
    expect(() =>
      Schema.decodeUnknownSync(SourceQuerySearchRequestSchema)({ ...request, limit: 101 }),
    ).toThrow(/Expected/u);
  });

  it('admits path-free intake notices with safe integer open revisions', () => {
    const intake = { batchGrantId: QUERY, viewerOpenRevision: 7 };
    const notice = { kind: 'folders', intake };
    expect(Schema.decodeUnknownSync(SourceIntakeNoticeSchema)(notice)).toEqual(notice);
    expect(
      Schema.decodeUnknownSync(SourceIntakeNoticeSchema)({ kind: 'rejected', code: 'folderBatchRejected' }),
    ).toEqual({ kind: 'rejected', code: 'folderBatchRejected' });
    for (const viewerOpenRevision of [-1, 1.5, Number.MAX_SAFE_INTEGER + 1]) {
      expect(() =>
        Schema.decodeUnknownSync(SourceFolderIntakeSchema)({ ...intake, viewerOpenRevision }),
      ).toThrow(/Expected/u);
    }
    expect(
      Schema.decodeUnknownSync(SourceFolderIntakeSchema)({ ...intake, path: '/private/folder' }),
    ).toEqual(intake);
  });
  it('accepts off-page selections and rejects repeated or absent display identities', () => {
    const response = { queryId: QUERY, revision: 7, items: [item] };
    expect(Schema.decodeUnknownSync(SourceQueryItemsSchema)(response)).toEqual(response);
    const request = {
      queryId: QUERY,
      expectedRevision: 7,
      filter: { minimumRating: null, favoriteOnly: false, label: null },
      sort: { field: 'name', direction: 'asc' },
      itemIds: [ITEM],
    };
    expect(Schema.decodeUnknownSync(SourceQueryItemsRequestSchema)(request)).toEqual(request);
    for (const itemIds of [[], [ITEM, ITEM.toUpperCase()], Array.from({ length: 5001 }, () => ITEM)]) {
      expect(() => Schema.decodeUnknownSync(SourceQueryItemsRequestSchema)({ ...request, itemIds })).toThrow(
        /Expected/u,
      );
    }
    for (const items of [
      [],
      [item, item],
      [{ ...item, asset: { ...item.asset, layoutIndex: null } }],
      [{ ...item, asset: { ...item.asset, rootId: QUERY } }],
    ]) {
      expect(() => Schema.decodeUnknownSync(SourceQueryItemsSchema)({ ...response, items })).toThrow(
        /Expected/u,
      );
    }
  });
  it('retains disconnected sources and distinguishes query, item and catalogue identities', () => {
    expect(
      Schema.decodeUnknownSync(ChosenSourcesSchema)([
        { rootId: ROOT, name: 'Disconnected', position: 3, chosenAtMs: 1, depth: 'direct', available: false },
      ])[0]?.available,
    ).toBe(false);
    expect(Schema.decodeUnknownSync(SourceQueryPageSchema)(page)).toEqual(page);
  });

  it('allows an emptied existing query but rejects empty or repeated new membership', () => {
    expect(
      Schema.decodeUnknownSync(SourceQuerySchema)({ queryId: QUERY, revision: 1, sourceIds: [] }).sourceIds,
    ).toEqual([]);
    for (const ids of [
      [],
      [ROOT, ROOT.toUpperCase()],
      Array.from({ length: 25 }, (_, index) => `00000000-0000-4000-8000-${String(index).padStart(12, '0')}`),
    ]) {
      expect(() => Schema.decodeUnknownSync(SourceQueryMembershipSchema)(ids)).toThrow(/Expected/u);
    }
  });

  it('rejects a fake query root and an unsafe numeric revision', () => {
    for (const invalid of [
      { queryId: QUERY, revision: 0, sourceIds: [QUERY] },
      { queryId: QUERY, revision: Number.MAX_SAFE_INTEGER + 1, sourceIds: [ROOT] },
    ]) {
      expect(() => Schema.decodeUnknownSync(SourceQuerySchema)(invalid)).toThrow(/Expected/u);
    }
  });

  it.each([
    { ...page, total: 6 },
    { ...page, total: 2 },
    { ...page, items: [item, item] },
    { ...page, items: [{ ...item, asset: { ...item.asset, layoutIndex: 0 } }] },
    { ...page, items: [{ ...item, asset: { ...item.asset, rootId: QUERY } }] },
    { ...page, items: [{ ...item, asset: { ...item.asset, canvasRect: [0, 0, 8, 8] } }] },
  ])('rejects incoherent page evidence %#', (invalid) => {
    expect(() => Schema.decodeUnknownSync(SourceQueryPageSchema)(invalid)).toThrow(/Expected/u);
  });

  it('accepts an empty page beyond the filtered result and rejects invalid requested bounds', () => {
    expect(Schema.decodeUnknownSync(SourceQueryPageSchema)({ ...page, offset: 20, items: [] }).items).toEqual(
      [],
    );
    for (const limit of [0, 5_001]) {
      expect(() =>
        Schema.decodeUnknownSync(SourceQueryPageRequestSchema)({
          queryId: QUERY,
          expectedRevision: 0,
          filter: { minimumRating: null, favoriteOnly: false, label: null },
          sort: { field: 'name', direction: 'asc' },
          offset: 0,
          limit,
        }),
      ).toThrow(/Expected/u);
    }
  });
});

describe('source selection and resume contracts', () => {
  const request = {
    queryId: QUERY,
    expectedRevision: 2,
    filter: { minimumRating: null, favoriteOnly: false, label: null },
    sort: { field: 'name', direction: 'asc' },
    selectedItemIds: [ITEM],
    activeItemId: ITEM,
    selectionAnchorItemId: ITEM,
    fallbackIndex: 19,
  } as const;
  it('keeps old v1 bookmarks valid and strips paths/image payloads from new complete selections', () => {
    const old = {
      version: 1,
      queryId: QUERY,
      filter: request.filter,
      sort: request.sort,
      activeItemId: ITEM,
      activeIndex: 19,
      pageOffset: 0,
      layout: 'focus',
    };
    expect(Schema.decodeUnknownSync(SourceQueryResumeSchema)(old)).toEqual(old);
    const saved = { ...old, selectedItemIds: [ITEM], selectionAnchorItemId: ITEM, windowLimit: 512 };
    expect(
      Schema.decodeUnknownSync(SourceQueryResumeSchema)({ ...saved, paths: ['private'], pixels: 'bytes' }),
    ).toEqual(saved);
    expect(() =>
      Schema.decodeUnknownSync(SourceQueryResumeSchema)({ ...saved, selectedItemIds: [ITEM, ITEM] }),
    ).toThrow(/Expected/u);
  });
  it('requires bounded unique selections and a coherent active identity/ordinal', () => {
    const response = {
      queryId: QUERY,
      revision: 2,
      total: 20,
      selectedItemIds: [ITEM],
      activeItemId: ITEM,
      activeIndex: 19,
      selectionAnchorItemId: ITEM,
    };
    expect(Schema.decodeUnknownSync(SourceQuerySelectionRequestSchema)(request)).toEqual(request);
    expect(Schema.decodeUnknownSync(SourceQuerySelectionSchema)(response)).toEqual(response);
    for (const changed of [
      { activeIndex: 20 },
      { activeItemId: ROOT },
      { selectedItemIds: [] },
      { selectedItemIds: [ITEM, ITEM] },
    ])
      expect(() => Schema.decodeUnknownSync(SourceQuerySelectionSchema)({ ...response, ...changed })).toThrow(
        /Expected/u,
      );
    expect(() =>
      Schema.decodeUnknownSync(SourceQuerySelectionRequestSchema)({
        ...request,
        selectedItemIds: [ITEM, ITEM],
      }),
    ).toThrow(/Expected/u);
  });
});
