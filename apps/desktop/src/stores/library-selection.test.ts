import type { BrowseAsset } from '@atlas/contracts';
import { describe, expect, it } from 'vitest';

import {
  applyAssetSelection,
  moveAssetSelection,
  moveAssetSelectionToBoundary,
  selectAllAssets,
} from './library-selection';

const assets = Array.from({ length: 5 }, (_, index) => asset(index));

function asset(index: number): BrowseAsset {
  return {
    assetId: `asset-${index}`,
    locationKey: `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`,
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
  };
}

function state(overrides: Partial<Parameters<typeof applyAssetSelection>[0]> = {}) {
  return {
    assets,
    selectedAssetId: 'asset-1',
    selectedAssetIds: ['asset-1'],
    selectionAnchorId: 'asset-1',
    ...overrides,
  };
}

describe('library selection', () => {
  it('builds an ordered range from the stable anchor', () => {
    expect(applyAssetSelection(state(), 'asset-4', 'range')).toEqual({
      selectedAssetId: 'asset-4',
      selectedAssetIds: ['asset-1', 'asset-2', 'asset-3', 'asset-4'],
      selectionAnchorId: 'asset-1',
    });
  });

  it('never moves beyond catalogue boundaries', () => {
    expect(moveAssetSelection(state(), -20, false).selectedAssetId).toBe('asset-0');
    expect(moveAssetSelection(state(), 20, false).selectedAssetId).toBe('asset-4');
    expect(moveAssetSelectionToBoundary(state(), 'last', false).selectedAssetId).toBe('asset-4');
  });

  it('preserves catalogue order for toggle and select-all', () => {
    const toggled = applyAssetSelection(
      state({ selectedAssetIds: ['asset-1', 'asset-3'] }),
      'asset-2',
      'toggle',
    );
    expect(toggled.selectedAssetIds).toEqual(['asset-1', 'asset-2', 'asset-3']);
    expect(selectAllAssets(state()).selectedAssetIds).toEqual(assets.map(({ assetId }) => assetId));
  });

  it('ignores identifiers outside the resident window', () => {
    expect(applyAssetSelection(state(), 'outside', 'replace')).toEqual({
      selectedAssetId: 'asset-1',
      selectedAssetIds: ['asset-1'],
      selectionAnchorId: 'asset-1',
    });
  });
});
