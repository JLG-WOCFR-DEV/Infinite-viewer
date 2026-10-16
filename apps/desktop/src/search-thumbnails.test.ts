import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { BROWSE_PREVIEW_EDGE, previewKey } from './hooks/preview-scheduling';
import {
  librarySearchCapLabel,
  planSearchThumbnails,
  searchThumbnailJobsToCancel,
  wantedSearchThumbnailKeys,
} from './search-thumbnails';

const CACHED = 'ab/cd/deadbeef/g0001/decoder-2/srgb/thumbnail/lod-160.rgba';

function asset(index: number, previewCachePath: string | null = null): BrowseAsset {
  return {
    assetId: `asset-${index.toString()}`,
    locationKey: `location-${index.toString()}`,
    rootId: 'root',
    layoutIndex: index,
    relativePath: `folder/image-${index.toString()}.jpg`,
    fileName: `image-${index.toString()}.jpg`,
    mediaType: 'image/jpeg',
    width: 4000,
    height: 3000,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 2,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath,
    canvasRect: null,
  };
}

describe('search thumbnails', () => {
  it('requests a cold visible result once and leaves cached or hidden rows alone', () => {
    const cold = asset(0);
    const cached = asset(1, CACHED);
    const hidden = asset(2);
    const visible = new Set([cold.locationKey, cached.locationKey]);
    const first = planSearchThumbnails({
      assets: [cold, cached, hidden],
      visibleLocationKeys: visible,
      submittedKeys: new Set(),
      slots: 4,
    });
    expect(first).toEqual([cold]);
    const submitted = new Set([previewKey(cold, BROWSE_PREVIEW_EDGE)]);
    expect(
      planSearchThumbnails({
        assets: [cold, cached, hidden],
        visibleLocationKeys: visible,
        submittedKeys: submitted,
        slots: 4,
      }),
    ).toEqual([]);
  });

  it('stops at the shared preview slot budget', () => {
    const assets = [asset(0), asset(1), asset(2)];
    const visible = new Set(assets.map((item) => item.locationKey));
    expect(
      planSearchThumbnails({
        assets,
        visibleLocationKeys: visible,
        submittedKeys: new Set(),
        slots: 1,
      }).map((item) => item.locationKey),
    ).toEqual(['location-0']);
    expect(
      planSearchThumbnails({
        assets,
        visibleLocationKeys: visible,
        submittedKeys: new Set(),
        slots: 0,
      }),
    ).toEqual([]);
  });

  it('cancels a thumbnail job that left the visible page or received a preview', () => {
    const cold = asset(0);
    const warmed = asset(0, CACHED);
    const key = previewKey(cold, BROWSE_PREVIEW_EDGE);
    const jobs = new Map([['job-1', { key }]]);
    expect(
      searchThumbnailJobsToCancel(jobs, wantedSearchThumbnailKeys([cold], new Set([cold.locationKey]))),
    ).toEqual([]);
    expect(searchThumbnailJobsToCancel(jobs, wantedSearchThumbnailKeys([cold], new Set()))).toEqual([
      'job-1',
    ]);
    expect(
      searchThumbnailJobsToCancel(jobs, wantedSearchThumbnailKeys([warmed], new Set([warmed.locationKey]))),
    ).toEqual(['job-1']);
  });

  it('asks to narrow the query only when the page is capped', () => {
    expect(librarySearchCapLabel(40, 43)).toBe('40 sur 43, affinez la recherche');
    expect(librarySearchCapLabel(12, 12)).toBeNull();
    expect(librarySearchCapLabel(39, 80)).toBeNull();
  });
});
