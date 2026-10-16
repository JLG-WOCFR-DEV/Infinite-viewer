import type { BrowseAsset } from '@infinite-viewer/contracts';
import { beforeEach, describe, expect, it } from 'vitest';

import { buildPhotoFilmstrip } from '../photo-filmstrip-model';
import { useLibraryStore } from '../stores/use-library-store';
import { applyPreviewCacheNotification } from './preview-cache-notifications';

const ASSET: BrowseAsset = {
  assetId: 'asset',
  locationKey: 'location',
  rootId: 'root',
  layoutIndex: 0,
  relativePath: 'sample.png',
  fileName: 'sample.png',
  mediaType: 'image/png',
  width: 512,
  height: 384,
  rating: 0,
  favorite: false,
  label: null,
  missing: false,
  geometryRevision: 1,
  quarterTurns: 0,
  straightenDegrees: 0,
  crop: null,
  previewCachePath: null,
  canvasRect: null,
};
const CACHED = {
  assetId: ASSET.assetId,
  locationKey: ASSET.locationKey,
  geometryRevision: 1,
  cachePath: 'ab/cd/deadbeef/g0001/decoder-2/srgb/thumbnail/lod-160.rgba',
};

beforeEach(() => {
  useLibraryStore.setState({ ...useLibraryStore.getInitialState(), assets: [ASSET] }, true);
});

describe('persisted preview notifications', () => {
  it('makes a freshly decoded thumbnail available to the rail without reopening the library', () => {
    applyPreviewCacheNotification(CACHED);
    const items = buildPhotoFilmstrip(useLibraryStore.getState().assets, 0, 8, 'scheme');
    expect(items[0]?.thumbnailSrc).toBe(`ivthumb://localhost/${CACHED.cachePath}`);
  });

  it.each([
    { assetId: 'replaced-asset' },
    { locationKey: 'another-library-location' },
    { geometryRevision: 0 },
    { cachePath: '../private/thumbnail/lod-160.rgba' },
    { cachePath: 'ab/cd/thumbnail/lod-4096.rgba' },
    { cachePath: 'ab/cd/deadbeef/g0001/decoder-1/srgb/thumbnail/lod-160.rgba' },
  ])('ignores stale or unsuitable cache metadata: %o', (override) => {
    applyPreviewCacheNotification({ ...CACHED, ...override });
    expect(useLibraryStore.getState().assets[0]?.previewCachePath).toBeNull();
  });

  it('does not resynchronize the scene for a duplicate notification', () => {
    applyPreviewCacheNotification(CACHED);
    const assets = useLibraryStore.getState().assets;
    applyPreviewCacheNotification(CACHED);
    expect(useLibraryStore.getState().assets).toBe(assets);
  });
});
