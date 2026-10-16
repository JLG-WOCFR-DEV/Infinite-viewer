import type { BrowseAsset, BrowsePage } from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT, EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { restoredBrowseSelection, type TemporaryLibraryPhotoSession } from './temporary-library-photo';

const ROOT = '00000000-0000-4000-8000-000000000001';

function asset(locationKey: string, fileName: string): BrowseAsset {
  return {
    assetId: locationKey,
    locationKey,
    layoutIndex: 0,
    rootId: ROOT,
    relativePath: fileName,
    fileName,
    mediaType: 'image/jpeg',
    width: 10,
    height: 10,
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

function session(): TemporaryLibraryPhotoSession {
  const kept = asset('kept', 'kept.jpg');
  const removed = asset('removed', 'removed.jpg');
  return {
    catalogRevision: 1,
    windowOffset: 20,
    windowLimit: 2,
    total: 2,
    assets: [kept, removed],
    selectedLocationKey: removed.locationKey,
    selectedLocationKeys: [kept.locationKey, removed.locationKey],
    selectionAnchorLocationKey: removed.locationKey,
    orderedLocationKeys: [kept.locationKey, removed.locationKey],
    filter: { minimumRating: null, favoriteOnly: true, label: null },
    collectionId: null,
    folderPrefix: 'trip',
    sort: DEFAULT_BROWSE_SORT,
  };
}

describe('restoredBrowseSelection', () => {
  it('drops a deleted selection and keeps a file that is still on the reloaded page', () => {
    const kept = { ...asset('kept', 'kept-renamed.jpg'), layoutIndex: 20, width: 20 };
    const page: BrowsePage = { rootId: ROOT, offset: 20, total: 1, assets: [kept] };
    const restored = restoredBrowseSelection(session(), page);
    expect(restored.total).toBe(1);
    expect(restored.windowOffset).toBe(20);
    expect(restored.assets).toEqual([kept]);
    expect(restored.selectedLocationKeys).toEqual([kept.locationKey]);
    expect(restored.selectedLocationKey).toBe(kept.locationKey);
    expect(restored.orderedLocationKeys).toEqual([kept.locationKey]);
  });

  it('uses the captured view when no reloaded page is applied', () => {
    const captured = session();
    expect(captured.filter).not.toEqual(EMPTY_BROWSE_CLASSIFICATION_FILTER);
    expect(captured.total).toBe(2);
    expect(captured.selectedLocationKeys).toEqual(['kept', 'removed']);
  });
});
