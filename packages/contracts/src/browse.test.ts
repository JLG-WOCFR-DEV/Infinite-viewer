import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { SearchBrowsePageSchema } from './browse';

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
