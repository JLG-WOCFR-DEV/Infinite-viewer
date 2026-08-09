import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { ScanProgressSchema, SearchBrowsePageSchema } from './browse';

const SEARCH_ASSET = {
  assetId: 'asset-1',
  layoutIndex: 42,
  rootId: 'root-1',
  absolutePath: '/photos/bretagne.jpg',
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
} as const;

describe('SearchBrowsePageSchema', () => {
  it('keeps the canonical layout index attached to each search result', () => {
    const page = Schema.decodeUnknownSync(SearchBrowsePageSchema)({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      total: 1,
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
        assets: [{ ...SEARCH_ASSET, layoutIndex: -1 }],
      }),
    ).toThrow(/layoutIndex|nonNegative/);
  });
});

describe('ScanProgressSchema', () => {
  it('accepts a bounded completed batch snapshot', () => {
    const progress = Schema.decodeUnknownSync(ScanProgressSchema)({
      rootId: 'root-1',
      processedCount: 256,
      totalCount: 1_000,
      discoveredCount: 250,
      skippedCount: 10,
      issueCount: 6,
      committedCount: 250,
      completed: false,
    });

    expect(progress.processedCount).toBeLessThanOrEqual(progress.totalCount);
    expect(progress.committedCount).toBe(progress.discoveredCount);
  });

  it('rejects negative native counters', () => {
    expect(() =>
      Schema.decodeUnknownSync(ScanProgressSchema)({
        rootId: 'root-1',
        processedCount: -1,
        totalCount: 0,
        discoveredCount: 0,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 0,
        completed: false,
      }),
    ).toThrow(/processedCount|nonNegative/);
  });
});
