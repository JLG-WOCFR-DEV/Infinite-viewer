import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  applyLocationSet,
  applyLocationSelection,
  moveActiveLocationToSelectionBoundary,
  moveActiveLocationWithinSelection,
  moveLocationSelection,
  moveLocationSelectionToBoundary,
  removeResidentLocation,
  selectAllAssets,
} from './library-selection';

const assets = Array.from({ length: 5 }, (_, index) => asset(index));

function locationKey(index: number): string {
  return `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
}

function asset(index: number): BrowseAsset {
  return {
    assetId: `asset-${index}`,
    locationKey: locationKey(index),
    layoutIndex: index,
    rootId: 'root',
    relativePath: `${index}.jpg`,
    fileName: `${index}.jpg`,
    mediaType: 'image/jpeg',
    width: 4000,
    height: 3000,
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

function state(overrides: Partial<Parameters<typeof applyLocationSelection>[0]> = {}) {
  return {
    assets,
    selectedLocationKey: locationKey(1),
    selectedLocationKeys: [locationKey(1)],
    selectionAnchorLocationKey: locationKey(1),
    ...overrides,
  };
}

describe('library selection', () => {
  it('selects 50k identities outside a resident page without losing order, extras or the active item', () => {
    const order = Array.from({ length: 50_000 }, (_, index) => locationKey(index));
    const extra = locationKey(60_000);
    const requested = [extra, ...order.toReversed()];
    const original = [...requested];
    const selected = applyLocationSet(state({ orderedLocationKeys: order }), requested);
    expect(selected.selectedLocationKeys).toEqual([...order, extra]);
    expect(selected.selectedLocationKey).toBe(extra);
    expect(selected.selectionAnchorLocationKey).toBe(extra);
    expect(requested).toEqual(original);
    expect(applyLocationSet(state({ orderedLocationKeys: order }), [], 'add')).toEqual({
      selectedLocationKey: locationKey(1),
      selectedLocationKeys: [locationKey(1)],
      selectionAnchorLocationKey: locationKey(1),
    });
  });

  it('builds an ordered range from the stable anchor', () => {
    expect(applyLocationSelection(state(), locationKey(4), 'range')).toEqual({
      selectedLocationKey: locationKey(4),
      selectedLocationKeys: [locationKey(1), locationKey(2), locationKey(3), locationKey(4)],
      selectionAnchorLocationKey: locationKey(1),
    });
  });

  it('never moves beyond catalogue boundaries', () => {
    expect(moveLocationSelection(state(), -20, false).selectedLocationKey).toBe(locationKey(0));
    expect(moveLocationSelection(state(), 20, false).selectedLocationKey).toBe(locationKey(4));
    expect(moveLocationSelectionToBoundary(state(), 'last', false).selectedLocationKey).toBe(locationKey(4));
  });

  it('preserves catalogue order for toggle and select-all', () => {
    const toggled = applyLocationSelection(
      state({ selectedLocationKeys: [locationKey(1), locationKey(3)] }),
      locationKey(2),
      'toggle',
    );
    expect(toggled.selectedLocationKeys).toEqual([locationKey(1), locationKey(2), locationKey(3)]);
    expect(selectAllAssets(state()).selectedLocationKeys).toEqual(assets.map(({ locationKey: key }) => key));
  });

  it('activates one compared item without collapsing the multi-selection', () => {
    const compared = state({
      selectedLocationKeys: [locationKey(1), locationKey(2), locationKey(3)],
    });
    expect(applyLocationSelection(compared, locationKey(3), 'activate')).toEqual({
      selectedLocationKey: locationKey(3),
      selectedLocationKeys: [locationKey(1), locationKey(2), locationKey(3)],
      selectionAnchorLocationKey: locationKey(1),
    });
    expect(applyLocationSelection(compared, locationKey(4), 'activate')).toEqual({
      selectedLocationKey: locationKey(1),
      selectedLocationKeys: [locationKey(1), locationKey(2), locationKey(3)],
      selectionAnchorLocationKey: locationKey(1),
    });
  });

  it('moves the active comparison item without changing the ordered selection', () => {
    const compared = state({
      selectedLocationKey: locationKey(2),
      selectedLocationKeys: [locationKey(0), locationKey(2), locationKey(4)],
    });
    expect(moveActiveLocationWithinSelection(compared, 1)).toMatchObject({
      selectedLocationKey: locationKey(4),
      selectedLocationKeys: [locationKey(0), locationKey(2), locationKey(4)],
    });
    expect(moveActiveLocationWithinSelection(compared, -1).selectedLocationKey).toBe(locationKey(0));
    expect(moveActiveLocationWithinSelection(compared, 20).selectedLocationKey).toBe(locationKey(4));
    expect(moveActiveLocationToSelectionBoundary(compared, 'first').selectedLocationKey).toBe(locationKey(0));
    expect(moveActiveLocationToSelectionBoundary(compared, 'last').selectedLocationKey).toBe(locationKey(4));
  });

  it('ignores identifiers outside the ordered result', () => {
    expect(applyLocationSelection(state(), 'outside', 'replace')).toEqual({
      selectedLocationKey: locationKey(1),
      selectedLocationKeys: [locationKey(1)],
      selectionAnchorLocationKey: locationKey(1),
    });
  });

  it('keeps a resident range target when the ordered catalogue belongs to another library', () => {
    const loaded = asset(8);
    const stale = state({
      assets: [asset(0), asset(1), loaded],
      orderedLocationKeys: ['foreign-0', 'foreign-1'],
      selectedLocationKey: locationKey(0),
      selectedLocationKeys: [locationKey(0)],
      selectionAnchorLocationKey: locationKey(0),
    });
    expect(applyLocationSelection(stale, loaded.locationKey, 'range')).toEqual({
      selectedLocationKey: loaded.locationKey,
      selectedLocationKeys: [loaded.locationKey],
      selectionAnchorLocationKey: loaded.locationKey,
    });
  });

  it('selects a resident identity that the bounded snapshot has not listed yet', () => {
    const loaded = asset(8);
    const partial = state({
      assets: [asset(0), asset(1), loaded],
      orderedLocationKeys: [locationKey(0), locationKey(1)],
    });
    expect(applyLocationSelection(partial, loaded.locationKey, 'replace')).toEqual({
      selectedLocationKey: loaded.locationKey,
      selectedLocationKeys: [loaded.locationKey],
      selectionAnchorLocationKey: loaded.locationKey,
    });
  });

  it('selects and ranges across identities that are not in the resident page', () => {
    const fullOrder = [locationKey(0), locationKey(1), locationKey(2), locationKey(8), locationKey(9)];
    const partial = state({
      assets: [asset(0), asset(1)],
      orderedLocationKeys: fullOrder,
    });
    const selected = applyLocationSelection(partial, locationKey(8), 'replace');
    expect(selected.selectedLocationKey).toBe(locationKey(8));
    expect(selected.selectedLocationKeys).toEqual([locationKey(8)]);
    expect(selectAllAssets(partial).selectedLocationKeys).toEqual(fullOrder);
    expect(applyLocationSelection(partial, locationKey(9), 'range').selectedLocationKeys).toEqual([
      locationKey(1),
      locationKey(2),
      locationKey(8),
      locationKey(9),
    ]);
  });

  it('distinguishes two hardlink locations that share one asset identity', () => {
    const hardlinks = [asset(0), { ...asset(1), assetId: 'asset-0' }];
    const hardlinkState = {
      assets: hardlinks,
      selectedLocationKey: hardlinks[0]?.locationKey ?? null,
      selectedLocationKeys: hardlinks[0] ? [hardlinks[0].locationKey] : [],
      selectionAnchorLocationKey: hardlinks[0]?.locationKey ?? null,
    };
    expect(applyLocationSelection(hardlinkState, locationKey(1), 'replace')).toEqual({
      selectedLocationKey: locationKey(1),
      selectedLocationKeys: [locationKey(1)],
      selectionAnchorLocationKey: locationKey(1),
    });
  });

  it('advances Photo to the next resident image after a trash removal', () => {
    const resident = {
      assets,
      total: 5,
      catalogTotal: 5,
      selectedLocationKey: locationKey(2),
      selectedLocationKeys: [locationKey(2)],
      selectionAnchorLocationKey: locationKey(2),
      catalogRevision: 3,
    };
    expect(removeResidentLocation(resident, locationKey(2))?.selectedLocationKey).toBe(locationKey(3));
    expect(removeResidentLocation(resident, locationKey(4))?.selectedLocationKey).toBe(locationKey(3));
    expect(removeResidentLocation({ ...resident, assets: [asset(0)], total: 1 }, locationKey(0))).toEqual({
      assets: [],
      total: 0,
      catalogTotal: 4,
      selectedLocationKey: null,
      selectedLocationKeys: [],
      selectionAnchorLocationKey: null,
      catalogRevision: 4,
    });
  });
});
