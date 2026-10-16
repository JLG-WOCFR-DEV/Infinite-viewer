import type { BrowseAsset } from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT, EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { beforeEach, describe, expect, it } from 'vitest';

import type { TemporaryLibraryPhotoSession } from '../temporary-library-photo';
import { useLibraryStore } from './use-library-store';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';

function asset(
  index: number,
  fileName: string,
  assetId = `00000000-0000-4000-8000-${(index + 10).toString().padStart(12, '0')}`,
): BrowseAsset {
  return {
    assetId,
    locationKey: `00000000-0000-4000-8000-${(index + 100).toString().padStart(12, '0')}`,
    layoutIndex: index,
    rootId: ROOT_ID,
    relativePath: fileName,
    fileName,
    mediaType: 'image/jpeg',
    width: 4_000,
    height: 3_000,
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

beforeEach(() => {
  useLibraryStore.setState(useLibraryStore.getInitialState(), true);
});

describe('Canvas positions', () => {
  it('updates one location without touching another location for the same asset', () => {
    const first = asset(0, 'first.jpg');
    const sibling = asset(1, 'sibling.jpg', first.assetId);
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 2,
      offset: 0,
      assets: [first, sibling],
      issues: [],
    });

    useLibraryStore.getState().updateCanvasPosition(first.locationKey, [-120, 80, 320, 180]);

    expect(useLibraryStore.getState().assets[0]?.canvasRect).toEqual([-120, 80, 320, 180]);
    expect(useLibraryStore.getState().assets[1]?.canvasRect).toBeNull();
  });

  it('updates a selected Canvas group in one store transition', () => {
    const first = asset(0, 'first.jpg');
    const second = asset(1, 'second.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 2,
      offset: 0,
      assets: [first, second],
      issues: [],
    });

    useLibraryStore.getState().updateCanvasPositions([
      { locationKey: first.locationKey, rect: [-120, 80, 320, 180] },
      { locationKey: second.locationKey, rect: [240, 200, 160, 90] },
    ]);

    expect(useLibraryStore.getState().assets.map((candidate) => candidate.canvasRect)).toEqual([
      [-120, 80, 320, 180],
      [240, 200, 160, 90],
    ]);
  });
});

describe('library scan summary', () => {
  it('keeps a completed scan summary until a new folder selection starts', () => {
    const first = asset(0, 'a.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 1,
      offset: 0,
      assets: [first],
      issues: [],
      scanSummary: {
        discoveredCount: 1,
        skippedCount: 2,
        removedLocationCount: 3,
        recoveredFromScanId: '00000000-0000-4000-8000-000000000099',
      },
    });
    expect(useLibraryStore.getState().scanSummary).toEqual({
      discoveredCount: 1,
      skippedCount: 2,
      removedLocationCount: 3,
      recoveredFromScanId: '00000000-0000-4000-8000-000000000099',
    });

    useLibraryStore.getState().setStatus('ready');
    expect(useLibraryStore.getState().scanSummary?.discoveredCount).toBe(1);

    useLibraryStore.getState().setStatus('scanning');
    expect(useLibraryStore.getState().scanSummary).toBeNull();
  });
});

describe('classification-filtered browse view', () => {
  it('keeps the catalogue total while replacing the dense view and repairing selection', () => {
    const first = asset(0, 'a.jpg');
    const selected = asset(1, 'b.jpg');
    const filtered = { ...asset(0, 'c.jpg'), rating: 4, favorite: true, label: 'red' as const };
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 3,
      offset: 0,
      assets: [first, selected, { ...filtered, layoutIndex: 2 }],
      issues: [],
    });
    useLibraryStore.getState().selectLocation(selected.locationKey);

    useLibraryStore.getState().setBrowseView({ rootId: ROOT_ID, offset: 0, total: 1, assets: [filtered] }, 0);

    const state = useLibraryStore.getState();
    expect(state.catalogTotal).toBe(3);
    expect(state.total).toBe(1);
    expect(state.assets).toEqual([filtered]);
    expect(state.selectedLocationKey).toBe(filtered.locationKey);
    expect(state.selectedLocationKeys).toEqual([filtered.locationKey]);
    expect(state.orderedLocationKeys).toEqual([filtered.locationKey]);
  });

  it('keeps off-page Cmd+A identities when a same-total browse window refreshes', () => {
    const first = asset(0, 'a.jpg');
    const second = asset(1, 'b.jpg');
    const third = asset(2, 'c.jpg');
    const fourth = asset(3, 'd.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 4,
      offset: 0,
      assets: [first, second],
      issues: [],
    });
    useLibraryStore
      .getState()
      .setOrderedLocationKeys([first.locationKey, second.locationKey, third.locationKey, fourth.locationKey]);
    useLibraryStore.getState().selectLocationSet([first.locationKey, third.locationKey]);
    useLibraryStore
      .getState()
      .setBrowseView({ rootId: ROOT_ID, offset: 0, total: 4, assets: [first, second] }, 0);

    const state = useLibraryStore.getState();
    expect(state.catalogTotal).toBe(4);
    expect(state.total).toBe(4);
    expect(state.orderedLocationKeys).toEqual([
      first.locationKey,
      second.locationKey,
      third.locationKey,
      fourth.locationKey,
    ]);
    expect(state.selectedLocationKeys).toEqual([first.locationKey, third.locationKey]);
    expect(state.selectedLocationKey).toBe(first.locationKey);
  });

  it('keeps the catalogue total when a Focus page hydrates past a bounded identity snapshot', () => {
    const first = asset(0, 'image-00000.png');
    const selected = asset(1, 'image-00001.png');
    const next = asset(2, 'image-00002.png');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 4,
      offset: 0,
      assets: [first, selected],
      issues: [],
    });
    useLibraryStore.getState().selectLocation(selected.locationKey);

    useLibraryStore
      .getState()
      .setFocusWindow({ rootId: ROOT_ID, offset: 1, total: 4, assets: [selected, next] }, 0);
    useLibraryStore.getState().selectLocation(next.locationKey);

    const state = useLibraryStore.getState();
    expect(state.catalogTotal).toBe(4);
    expect(state.total).toBe(4);
    expect(state.selectedLocationKey).toBe(next.locationKey);
    expect(state.assets.map(({ fileName }) => fileName)).toEqual([
      'image-00000.png',
      'image-00001.png',
      'image-00002.png',
    ]);
    expect(state.orderedLocationKeys).toEqual([first.locationKey, selected.locationKey, next.locationKey]);
  });

  it('rejects a filtered page requested before a classification mutation', () => {
    const first = asset(0, 'a.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 1,
      offset: 0,
      assets: [first],
      issues: [],
    });
    useLibraryStore.getState().updateClassification({
      assetId: first.assetId,
      rating: 5,
      favorite: true,
      label: 'yellow',
    });
    useLibraryStore.getState().setBrowseView({ rootId: ROOT_ID, offset: 0, total: 0, assets: [] }, 0);

    const state = useLibraryStore.getState();
    expect(state.catalogRevision).toBe(1);
    expect(state.total).toBe(1);
    expect(state.assets[0]).toMatchObject({ rating: 5, favorite: true, label: 'yellow' });
  });
});

describe('library rename refresh', () => {
  it('reconciles a renamed selected location with authoritative order without merging hardlinks', () => {
    const first = asset(0, 'a.jpg');
    const selected = asset(1, 'b.jpg');
    const hardlink = asset(2, 'c.jpg', selected.assetId);
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 3,
      offset: 0,
      assets: [first, selected, hardlink],
      issues: [],
    });
    useLibraryStore.getState().selectLocation(selected.locationKey);

    const renamed = {
      ...selected,
      layoutIndex: 2,
      relativePath: 'z.jpg',
      fileName: 'z.jpg',
    };
    useLibraryStore.getState().reconcileRenameRefresh(
      {
        rootId: ROOT_ID,
        offset: 0,
        total: 3,
        assets: [first, { ...hardlink, layoutIndex: 1 }],
      },
      { rootId: ROOT_ID, total: 3, assets: [renamed] },
    );

    const state = useLibraryStore.getState();
    expect(state.assets.map(({ locationKey }) => locationKey)).toEqual([
      first.locationKey,
      hardlink.locationKey,
      selected.locationKey,
    ]);
    expect(state.assets.find(({ locationKey }) => locationKey === selected.locationKey)?.fileName).toBe(
      'z.jpg',
    );
    expect(state.assets.find(({ locationKey }) => locationKey === hardlink.locationKey)?.fileName).toBe(
      'c.jpg',
    );
    expect(state.selectedLocationKey).toBe(selected.locationKey);
    expect(state.catalogRevision).toBe(1);
  });

  it('rejects a browse page that was requested before an authoritative rename refresh', () => {
    const first = asset(0, 'a.jpg');
    const selected = asset(1, 'b.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 2,
      offset: 0,
      assets: [first, selected],
      issues: [],
    });

    const renamed = { ...selected, relativePath: 'z.jpg', fileName: 'z.jpg' };
    useLibraryStore
      .getState()
      .reconcileRenameRefresh(
        { rootId: ROOT_ID, offset: 0, total: 2, assets: [first, renamed] },
        { rootId: ROOT_ID, total: 2, assets: [renamed] },
      );
    useLibraryStore
      .getState()
      .setBrowseWindow({ rootId: ROOT_ID, offset: 0, total: 2, assets: [first, selected] }, 0);

    expect(useLibraryStore.getState().assets[1]?.fileName).toBe('z.jpg');
    useLibraryStore
      .getState()
      .setBrowseWindow({ rootId: ROOT_ID, offset: 0, total: 2, assets: [first, renamed] }, 1);
    expect(useLibraryStore.getState().assets[1]?.fileName).toBe('z.jpg');
  });

  it('rejects a Focus page that was requested before an authoritative rename refresh', () => {
    const first = asset(0, 'a.jpg');
    const selected = asset(1, 'b.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 2,
      offset: 0,
      assets: [first, selected],
      issues: [],
    });

    const renamed = { ...selected, layoutIndex: 0, relativePath: '0.jpg', fileName: '0.jpg' };
    useLibraryStore
      .getState()
      .reconcileRenameRefresh(
        { rootId: ROOT_ID, offset: 0, total: 2, assets: [renamed, { ...first, layoutIndex: 1 }] },
        { rootId: ROOT_ID, total: 2, assets: [renamed] },
      );
    useLibraryStore
      .getState()
      .setFocusWindow({ rootId: ROOT_ID, offset: 1, total: 2, assets: [selected] }, 0);

    const current = useLibraryStore
      .getState()
      .assets.find(({ locationKey }) => locationKey === selected.locationKey);
    expect(current?.fileName).toBe('0.jpg');
    expect(current?.layoutIndex).toBe(0);
  });
});

function temporaryPhotoSession(total = 2): TemporaryLibraryPhotoSession {
  const state = useLibraryStore.getState();
  return {
    catalogRevision: state.catalogRevision,
    windowOffset: state.windowOffset,
    windowLimit: state.windowLimit,
    total,
    assets: state.assets,
    selectedLocationKey: state.selectedLocationKey,
    selectedLocationKeys: state.selectedLocationKeys,
    selectionAnchorLocationKey: state.selectionAnchorLocationKey,
    orderedLocationKeys: state.orderedLocationKeys,
    filter: { minimumRating: null, favoriteOnly: true, label: null },
    collectionId: null,
    folderPrefix: null,
    sort: DEFAULT_BROWSE_SORT,
  };
}

describe('temporary whole-library Photo', () => {
  it('shows the navigable total in Photo and restores the filtered grid afterwards', () => {
    const first = asset(0, 'a.jpg');
    const second = asset(1, 'b.jpg');
    const globalHit = asset(42, 'global.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 100,
      offset: 0,
      assets: [first, second],
      issues: [],
    });
    useLibraryStore
      .getState()
      .setBrowseView({ rootId: ROOT_ID, offset: 0, total: 2, assets: [first, second] }, 0);
    useLibraryStore.getState().selectLocation(second.locationKey);
    useLibraryStore.getState().beginTemporaryLibraryPhoto(temporaryPhotoSession());
    useLibraryStore
      .getState()
      .setFocusWindow({ rootId: ROOT_ID, offset: 42, total: 100, assets: [globalHit] }, 0);
    useLibraryStore.getState().selectLocation(globalHit.locationKey);

    expect(useLibraryStore.getState().total).toBe(100);
    expect(useLibraryStore.getState().assets.some((item) => item.layoutIndex === 42)).toBe(true);
    useLibraryStore.getState().setBrowseView({ rootId: ROOT_ID, offset: 0, total: 1, assets: [first] }, 0);
    expect(useLibraryStore.getState().total).toBe(100);

    useLibraryStore.getState().finishTemporaryLibraryPhoto(null);
    const restored = useLibraryStore.getState();
    expect(restored.temporaryLibraryPhoto).toBeNull();
    expect(restored.total).toBe(2);
    expect(restored.assets.map((item) => item.fileName)).toEqual(['a.jpg', 'b.jpg']);
    expect(restored.selectedLocationKey).toBe(second.locationKey);
  });

  it('does not replace the captured grid when a second whole-library open arrives', () => {
    const first = asset(0, 'a.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 2,
      offset: 0,
      assets: [first],
      issues: [],
    });
    const captured = temporaryPhotoSession(2);
    useLibraryStore.getState().beginTemporaryLibraryPhoto(captured);
    useLibraryStore.getState().beginTemporaryLibraryPhoto({
      ...captured,
      total: 999,
      filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
    });
    useLibraryStore.getState().finishTemporaryLibraryPhoto(null);
    expect(useLibraryStore.getState().total).toBe(2);
  });
});

describe('library watcher refresh', () => {
  it('advances only the active root revision and fences an older browse page', () => {
    const first = asset(0, 'a.jpg');
    useLibraryStore.getState().setLibrary({
      rootId: ROOT_ID,
      rootPath: '/library',
      total: 1,
      offset: 0,
      assets: [first],
      issues: [],
    });

    useLibraryStore.getState().reconcileWatchRescan('00000000-0000-4000-8000-000000000099', 99);
    expect(useLibraryStore.getState().catalogRevision).toBe(0);
    expect(useLibraryStore.getState().catalogTotal).toBe(1);

    useLibraryStore.getState().reconcileWatchRescan(ROOT_ID, 2);
    useLibraryStore.getState().setBrowseView({ rootId: ROOT_ID, offset: 0, total: 0, assets: [] }, 0);
    expect(useLibraryStore.getState().catalogRevision).toBe(1);
    expect(useLibraryStore.getState().catalogTotal).toBe(2);
    expect(useLibraryStore.getState().assets).toEqual([first]);
  });
});

describe('explicit source removal', () => {
  it('clears only the expected open root and retires all of its resident and selection state', () => {
    const store = useLibraryStore.getState();
    store.setLibrary({
      rootId: ROOT_ID,
      rootPath: 'fixture',
      total: 1,
      offset: 0,
      assets: [asset(0, 'first.jpg')],
      issues: [],
    });
    useLibraryStore.getState().selectLocation(asset(0, 'first.jpg').locationKey);
    useLibraryStore.getState().clearLibrary('00000000-0000-4000-8000-000000000099');
    expect(useLibraryStore.getState().rootId).toBe(ROOT_ID);
    const revision = useLibraryStore.getState().catalogRevision;
    useLibraryStore.getState().clearLibrary(ROOT_ID);
    expect(useLibraryStore.getState()).toMatchObject({
      rootId: null,
      status: 'idle',
      assets: [],
      total: 0,
      catalogTotal: 0,
      selectedLocationKeys: [],
      selectedLocationKey: null,
      orderedLocationKeys: [],
      temporaryLibraryPhoto: null,
      catalogRevision: revision + 1,
    });
  });
});
