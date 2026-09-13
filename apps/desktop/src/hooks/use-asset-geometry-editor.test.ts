import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  createCropPresetDraft,
  createFreeCropDraft,
  createStraightenCropDraft,
  draftForLocation,
} from './use-asset-geometry-editor';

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
    ...overrides,
  };
}

describe('asset geometry draft model', () => {
  it('keeps original crop unlocked from pixels but locks interaction to the source aspect', () => {
    expect(createCropPresetDraft(asset(), null, null)).toEqual({
      assetId: 'asset-1',
      aspectRatio: null,
      lockedAspectRatio: 1.5,
      crop: null,
      straightenDegrees: 0,
    });
  });

  it('starts a free crop from the full normalized source', () => {
    expect(createFreeCropDraft(asset(), null)).toEqual({
      assetId: 'asset-1',
      aspectRatio: null,
      lockedAspectRatio: null,
      crop: { x: 0, y: 0, width: 1, height: 1 },
      straightenDegrees: 0,
    });
  });

  it('clamps straighten and fits the crop inside the rotated source', () => {
    const draft = createStraightenCropDraft(asset(), null, 90);

    expect(draft.straightenDegrees).toBe(45);
    expect(draft.lockedAspectRatio).toBe(1.5);
    expect(draft.crop).not.toBeNull();
    expect(draft.crop?.width).toBeLessThan(1);
    expect(draft.crop?.height).toBeLessThan(1);
  });

  it('keeps a free crop unlocked while straightening its preview', () => {
    const draft = createStraightenCropDraft(asset(), createFreeCropDraft(asset(), null), 5);

    expect(draft.aspectRatio).toBeNull();
    expect(draft.lockedAspectRatio).toBeNull();
    expect(draft.straightenDegrees).toBe(5);
  });

  it('fails closed when straighten has no source dimensions', () => {
    expect(() => createStraightenCropDraft(asset({ width: null }), null, 5)).toThrow(
      'Les dimensions de l’image sont nécessaires pour le redressement.',
    );
  });
});

describe('draftForLocation', () => {
  it('discards a crop draft when the selection location changes', () => {
    const draft = createFreeCropDraft(asset(), null);
    expect(draftForLocation({ key: 'location-a', value: draft }, 'location-b')).toBeNull();
    expect(draftForLocation({ key: 'location-a', value: draft }, 'location-a')).toEqual(draft);
  });
});
