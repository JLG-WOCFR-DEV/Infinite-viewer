import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { createLibrarySelectionView } from './use-library-selection-view';

function asset(assetId: string, locationKey: string): BrowseAsset {
  return {
    assetId,
    locationKey,
    layoutIndex: 0,
    rootId: '00000000-0000-4000-8000-000000000001',
    relativePath: `${locationKey}.png`,
    fileName: `${locationKey}.png`,
    mediaType: 'image/png',
    width: 1,
    height: 1,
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
  };
}

describe('createLibrarySelectionView', () => {
  it('preserves selection order and reports locations outside the loaded window', () => {
    const first = asset('asset-1', 'location-1');
    const second = asset('asset-2', 'location-2');
    const view = createLibrarySelectionView([first, second], 'location-2', [
      'location-2',
      'missing-location',
      'location-1',
    ]);
    expect(view.selectedAsset).toBe(second);
    expect(view.selectedAssets).toEqual([second, first]);
    expect(view.unresolvedSelectedCount).toBe(1);
    expect(view.selectionFullyResident).toBe(false);
    expect(view.selectedLocationCount).toBe(3);
  });

  it('deduplicates content assets while retaining distinct selected locations', () => {
    const firstLocation = asset('asset-1', 'location-1');
    const secondLocation = asset('asset-1', 'location-2');
    const view = createLibrarySelectionView([firstLocation, secondLocation], 'location-1', [
      'location-1',
      'location-2',
    ]);
    expect(view.selectedAssets).toHaveLength(2);
    expect(view.selectedContentAssets).toEqual([secondLocation]);
  });
});
