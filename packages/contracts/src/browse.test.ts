import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  AssetNoteSchema,
  BrowseClassificationFilterSchema,
  BrowseFoldersSchema,
  BrowseSortSchema,
  CanvasPositionBatchUpdateSchema,
  CollectionMembershipMutationSchema,
  ManualCollectionSummariesSchema,
  RecentLibrarySummariesSchema,
  ScanProgressSchema,
  SearchBrowsePageSchema,
} from './browse';

const SEARCH_ASSET = {
  assetId: 'asset-1',
  locationKey: '00000000-0000-4000-8000-000000000001',
  layoutIndex: 42,
  rootId: 'root-1',
  relativePath: 'bretagne.jpg',
  fileName: 'bretagne.jpg',
  mediaType: 'image/jpeg',
  width: 6_000,
  height: 4_000,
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
} as const;

describe('CanvasPositionBatchUpdateSchema', () => {
  it('keeps location identities distinct in a group commit', () => {
    const update = Schema.decodeUnknownSync(CanvasPositionBatchUpdateSchema)({
      rootId: 'root-1',
      positions: [
        { locationKey: '00000000-0000-4000-8000-000000000001', rect: [-120, 80, 320, 180] },
        { locationKey: '00000000-0000-4000-8000-000000000002', rect: [240, 200, 160, 90] },
      ],
    });

    expect(update.positions).toHaveLength(2);
  });
});

describe('AssetNoteSchema', () => {
  it('accepts a Unicode note at the durable bound', () => {
    const note = Schema.decodeUnknownSync(AssetNoteSchema)({
      assetId: 'asset-1',
      note: 'Café d’été 日本語',
    });
    expect(note.note).toBe('Café d’été 日本語');
  });

  it('rejects a note longer than 8192 characters', () => {
    expect(() =>
      Schema.decodeUnknownSync(AssetNoteSchema)({
        assetId: 'asset-1',
        note: 'é'.repeat(8_193),
      }),
    ).toThrow(/Expected/);
  });
});

describe('BrowseClassificationFilterSchema', () => {
  it('accepts combined minimum-rating, favourite and label constraints', () => {
    expect(
      Schema.decodeUnknownSync(BrowseClassificationFilterSchema)({
        minimumRating: 4,
        favoriteOnly: true,
        label: 'yellow',
      }),
    ).toEqual({ minimumRating: 4, favoriteOnly: true, label: 'yellow' });
  });

  it('accepts a captured-date sort without treating it as a classification filter', () => {
    expect(Schema.decodeUnknownSync(BrowseSortSchema)({ field: 'captured', direction: 'desc' })).toEqual({
      field: 'captured',
      direction: 'desc',
    });
  });

  it.each([0, 6])('rejects minimum rating %s outside the filter range', (minimumRating) => {
    expect(() =>
      Schema.decodeUnknownSync(BrowseClassificationFilterSchema)({
        minimumRating,
        favoriteOnly: false,
        label: null,
      }),
    ).toThrow(/minimumRating|between/);
  });
});

describe('BrowseFoldersSchema', () => {
  it('accepts nested prefixes with recursive asset counts', () => {
    expect(
      Schema.decodeUnknownSync(BrowseFoldersSchema)([
        { prefix: 'travel', name: 'travel', depth: 0, assetCount: 3 },
        { prefix: 'travel/italy', name: 'italy', depth: 1, assetCount: 1 },
      ]),
    ).toEqual([
      { prefix: 'travel', name: 'travel', depth: 0, assetCount: 3 },
      { prefix: 'travel/italy', name: 'italy', depth: 1, assetCount: 1 },
    ]);
  });

  it('rejects empty prefixes and depths outside the tree bound', () => {
    expect(() =>
      Schema.decodeUnknownSync(BrowseFoldersSchema)([
        { prefix: '', name: 'travel', depth: 0, assetCount: 1 },
      ]),
    ).toThrow(/prefix|minLength/);
    expect(() =>
      Schema.decodeUnknownSync(BrowseFoldersSchema)([
        { prefix: 'travel', name: 'travel', depth: 6, assetCount: 1 },
      ]),
    ).toThrow(/depth|between/);
  });
});

describe('RecentLibrarySummariesSchema', () => {
  it('keeps opaque roots and bounded display metadata at the IPC boundary', () => {
    expect(
      Schema.decodeUnknownSync(RecentLibrarySummariesSchema)([
        { rootId: 'root-1', rootPath: 'Studio', total: 42 },
      ]),
    ).toEqual([{ rootId: 'root-1', rootPath: 'Studio', total: 42 }]);
  });

  it('rejects negative catalogue totals', () => {
    expect(() =>
      Schema.decodeUnknownSync(RecentLibrarySummariesSchema)([
        { rootId: 'root-1', rootPath: 'Studio', total: -1 },
      ]),
    ).toThrow(/total|nonNegative/);
  });
});

describe('manual collection schemas', () => {
  it('accepts bounded summaries and membership mutation counts', () => {
    const collectionId = '00000000-0000-4000-8000-000000000099';
    expect(
      Schema.decodeUnknownSync(ManualCollectionSummariesSchema)([
        { collectionId, name: 'Portfolio', assetCount: 12 },
      ]),
    ).toEqual([{ collectionId, name: 'Portfolio', assetCount: 12 }]);
    expect(
      Schema.decodeUnknownSync(CollectionMembershipMutationSchema)({ collectionId, changedCount: 2 }),
    ).toEqual({ collectionId, changedCount: 2 });
  });

  it('rejects malformed identities, empty names and negative counts', () => {
    expect(() =>
      Schema.decodeUnknownSync(ManualCollectionSummariesSchema)([
        { collectionId: 'collection-1', name: '', assetCount: -1 },
      ]),
    ).toThrow(/collectionId|UUID|name|assetCount/);
  });
});

describe('SearchBrowsePageSchema', () => {
  it('keeps the canonical layout index attached to each search result', () => {
    const page = Schema.decodeUnknownSync(SearchBrowsePageSchema)({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      total: 1,
      contextTotal: 100,
      assets: [SEARCH_ASSET],
    });

    expect(page.assets[0]?.layoutIndex).toBe(42);
  });

  it('rejects malformed result geometry before it reaches React', () => {
    expect(() =>
      Schema.decodeUnknownSync(SearchBrowsePageSchema)({
        rootId: 'root-1',
        query: 'bretagne',
        offset: 0,
        total: 1,
        contextTotal: 1,
        assets: [{ ...SEARCH_ASSET, layoutIndex: -1 }],
      }),
    ).toThrow(/layoutIndex|nonNegative/);
  });

  it('requires an opaque location capability for every browse result', () => {
    const { locationKey: _, ...withoutLocationKey } = SEARCH_ASSET;
    expect(() =>
      Schema.decodeUnknownSync(SearchBrowsePageSchema)({
        rootId: 'root-1',
        query: 'bretagne',
        offset: 0,
        total: 1,
        contextTotal: 1,
        assets: [withoutLocationKey],
      }),
    ).toThrow(/locationKey/);
  });

  it('accepts a persisted positive Canvas rectangle and rejects zero-sized placement', () => {
    const page = Schema.decodeUnknownSync(SearchBrowsePageSchema)({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      total: 1,
      contextTotal: 1,
      assets: [{ ...SEARCH_ASSET, canvasRect: [-120.5, 87.25, 320, 180] }],
    });
    expect(page.assets[0]?.canvasRect).toEqual([-120.5, 87.25, 320, 180]);
    expect(() =>
      Schema.decodeUnknownSync(SearchBrowsePageSchema)({
        rootId: 'root-1',
        query: 'bretagne',
        offset: 0,
        total: 1,
        contextTotal: 1,
        assets: [{ ...SEARCH_ASSET, canvasRect: [0, 0, 0, 180] }],
      }),
    ).toThrow(/canvasRect|positive/);
  });
});

describe('ScanProgressSchema', () => {
  it('accepts a bounded completed batch snapshot', () => {
    const progress = Schema.decodeUnknownSync(ScanProgressSchema)({
      scanId: '00000000-0000-4000-8000-000000000001',
      rootId: 'root-1',
      processedCount: 256,
      totalCount: 1_000,
      discoveredCount: 250,
      skippedCount: 10,
      issueCount: 6,
      committedCount: 250,
      recoveredFromScanId: null,
      completed: false,
    });

    expect(progress.processedCount).toBeLessThanOrEqual(progress.totalCount);
    expect(progress.committedCount).toBe(progress.discoveredCount);
  });

  it('rejects negative native counters', () => {
    expect(() =>
      Schema.decodeUnknownSync(ScanProgressSchema)({
        scanId: '00000000-0000-4000-8000-000000000001',
        rootId: 'root-1',
        processedCount: -1,
        totalCount: 0,
        discoveredCount: 0,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 0,
        recoveredFromScanId: null,
        completed: false,
      }),
    ).toThrow(/processedCount|nonNegative/);
  });

  it('rejects malformed scan identities at the IPC boundary', () => {
    expect(() =>
      Schema.decodeUnknownSync(ScanProgressSchema)({
        scanId: 'scan-1',
        rootId: 'root-1',
        processedCount: 0,
        totalCount: 0,
        discoveredCount: 0,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 0,
        recoveredFromScanId: null,
        completed: false,
      }),
    ).toThrow(/scanId|UUID/);
  });
});
