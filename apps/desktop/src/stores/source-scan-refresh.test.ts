import type { BrowseAsset, ScanFolderResult } from '@infinite-viewer/contracts';
import { afterEach, describe, expect, it } from 'vitest';

import { useLibraryStore } from './use-library-store';

const ROOT = '00000000-0000-4000-8000-000000000001';
const scan: ScanFolderResult = {
  rootId: ROOT,
  rootPath: 'source',
  scanId: 'scan',
  discoveredCount: 2,
  skippedCount: 0,
  issueCount: 0,
  removedLocationCount: 0,
  recoveredFromScanId: null,
  issues: [],
};
const asset = (index: number): BrowseAsset => ({
  rootId: ROOT,
  assetId: `asset-${index}`,
  locationKey: `location-${index}`,
  layoutIndex: index,
  relativePath: `${index}.png`,
  fileName: `${index}.png`,
  mediaType: 'image/png',
  width: 10,
  height: 10,
  rating: 5,
  favorite: true,
  label: 'yellow',
  missing: false,
  geometryRevision: 0,
  quarterTurns: 0,
  straightenDegrees: 0,
  crop: null,
  previewCachePath: null,
  canvasRect: null,
});
afterEach(() => useLibraryStore.setState(useLibraryStore.getInitialState()));

describe('source rescan publication', () => {
  it('refreshes totals and issues without replacing the current page, selection or its ordering', () => {
    const assets = [asset(512), asset(513)];
    const state = useLibraryStore.getState();
    state.setLibrary({ rootId: ROOT, rootPath: 'source', total: 1000, offset: 512, assets, issues: [] });
    state.selectLocationSet(assets.map((entry) => entry.locationKey));
    state.selectLocation('location-513', 'activate');
    const before = useLibraryStore.getState();
    expect(before.selectedLocationKey).toBe('location-513');
    expect(before.selectedLocationKeys).toEqual(['location-512', 'location-513']);
    before.setStatus('scanning');
    before.completeSourceScan(scan, 1200);
    const after = useLibraryStore.getState();
    expect(after.status).toBe('ready');
    expect(after.catalogTotal).toBe(1200);
    expect(after.catalogRevision).toBe(before.catalogRevision + 1);
    expect(after.assets).toBe(before.assets);
    expect(after.windowOffset).toBe(512);
    expect(after.selectedLocationKey).toBe('location-513');
    expect(after.selectedLocationKeys).toEqual(before.selectedLocationKeys);
    expect(after.orderedLocationKeys).toEqual(before.orderedLocationKeys);
    expect(after.scanSummary?.discoveredCount).toBe(2);
  });

  it('ignores a completed scan for a source that has since been replaced', () => {
    useLibraryStore
      .getState()
      .setLibrary({ rootId: 'other', rootPath: 'other', total: 0, offset: 0, assets: [], issues: [] });
    const before = useLibraryStore.getState();
    before.completeSourceScan(scan, 1200);
    expect(useLibraryStore.getState()).toEqual(before);
  });
});
