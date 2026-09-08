import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import {
  resolveClassificationTargets,
  uniqueContentAssets,
  type ReadClassificationLocations,
} from './resolve-classification-targets';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';

function asset(assetId: string, locationKey: string, rating = 0): BrowseAsset {
  return {
    assetId,
    locationKey,
    layoutIndex: 0,
    rootId: ROOT_ID,
    relativePath: `${locationKey}.png`,
    fileName: `${locationKey}.png`,
    mediaType: 'image/png',
    width: 1,
    height: 1,
    rating,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  };
}

describe('resolveClassificationTargets', () => {
  it('uses resident assets when every selected location is already loaded', async () => {
    const first = asset('asset-1', 'location-1', 1);
    const second = asset('asset-2', 'location-2', 2);
    const readLocations = vi.fn<ReadClassificationLocations>();
    await expect(
      resolveClassificationTargets(
        {
          rootId: ROOT_ID,
          selectedLocationKeys: ['location-2', 'location-1'],
          residentAssets: [first, second],
        },
        readLocations,
      ),
    ).resolves.toEqual([second, first]);
    expect(readLocations).not.toHaveBeenCalled();
  });

  it('loads the complete selection instead of classifying the resident page alone', async () => {
    const resident = asset('asset-1', 'location-1', 1);
    const distant = asset('asset-80', 'location-80', 0);
    const readLocations = vi.fn<ReadClassificationLocations>(async () => ({
      rootId: ROOT_ID,
      total: 80,
      assets: [resident, distant],
    }));
    await expect(
      resolveClassificationTargets(
        {
          rootId: ROOT_ID,
          selectedLocationKeys: ['location-1', 'location-80'],
          residentAssets: [resident],
        },
        readLocations,
      ),
    ).resolves.toEqual([resident, distant]);
    expect(readLocations).toHaveBeenCalledWith(ROOT_ID, ['location-1', 'location-80']);
  });

  it('refuses a partial catalogue response instead of applying the visible page', async () => {
    const resident = asset('asset-1', 'location-1');
    const readLocations = vi.fn<ReadClassificationLocations>(async () => ({
      rootId: ROOT_ID,
      total: 80,
      assets: [resident],
    }));
    await expect(
      resolveClassificationTargets(
        {
          rootId: ROOT_ID,
          selectedLocationKeys: ['location-1', 'location-80'],
          residentAssets: [resident],
        },
        readLocations,
      ),
    ).rejects.toThrow(/n’a pas renvoyé toutes les identités/);
  });

  it('deduplicates hardlinked locations to one content asset', () => {
    const first = asset('asset-1', 'location-1');
    const second = asset('asset-1', 'location-2');
    expect(uniqueContentAssets([first, second])).toEqual([second]);
  });
});
