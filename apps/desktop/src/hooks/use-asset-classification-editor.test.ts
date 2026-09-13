import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  classificationChangesForIntent,
  createAssetClassificationUpdates,
  errorForSelection,
} from './use-asset-classification-editor';

function asset(overrides: Partial<BrowseAsset> = {}): BrowseAsset {
  return {
    assetId: 'asset-1',
    locationKey: '00000000-0000-4000-8000-000000000001',
    layoutIndex: 0,
    rootId: 'root-1',
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 1_200,
    height: 800,
    rating: 2,
    favorite: true,
    label: 'yellow',
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
    ...overrides,
  };
}

describe('createAssetClassificationUpdates', () => {
  it('applies partial changes while preserving every unspecified field per asset', () => {
    expect(
      createAssetClassificationUpdates(
        [asset(), asset({ assetId: 'asset-2', rating: 4, favorite: false, label: 'blue' })],
        { rating: 5 },
      ),
    ).toEqual([
      { assetId: 'asset-1', rating: 5, favorite: true, label: 'yellow' },
      { assetId: 'asset-2', rating: 5, favorite: false, label: 'blue' },
    ]);
  });

  it('distinguishes an omitted label from an explicit label removal', () => {
    expect(createAssetClassificationUpdates([asset()], {})[0]?.label).toBe('yellow');
    expect(createAssetClassificationUpdates([asset()], { label: null })[0]?.label).toBeNull();
  });
});

describe('classificationChangesForIntent', () => {
  it('toggles favorite from the complete resolved set, not only resident assets', () => {
    const residentFavorite = asset();
    const distantUnset = asset({ assetId: 'asset-80', favorite: false });
    expect(classificationChangesForIntent([residentFavorite], { toggleFavorite: true })).toEqual({
      favorite: false,
    });
    expect(
      classificationChangesForIntent([residentFavorite, distantUnset], { toggleFavorite: true }),
    ).toEqual({ favorite: true });
  });

  it('clears a label only when every resolved asset already has it', () => {
    expect(classificationChangesForIntent([asset()], { toggleLabel: 'yellow' })).toEqual({
      label: null,
    });
    expect(
      classificationChangesForIntent([asset(), asset({ assetId: 'asset-2', label: 'red' })], {
        toggleLabel: 'yellow',
      }),
    ).toEqual({ label: 'yellow' });
  });
});

describe('errorForSelection', () => {
  it('hides a classification error after the selection key changes', () => {
    expect(errorForSelection({ selectionKey: 'location-a', message: 'échec' }, 'location-b')).toBeNull();
    expect(errorForSelection({ selectionKey: 'location-a', message: 'échec' }, 'location-a')).toBe('échec');
  });
});
