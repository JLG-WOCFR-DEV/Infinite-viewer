import {
  DEFAULT_BROWSE_SORT,
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  ViewportScenePayloadSchema,
  type SourceQueryItem,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';
import { sourceQueryDisplayAssets } from './browse-display-asset';
import { buildPreviewCandidates } from './hooks/preview-scheduling';
import { createLibrarySelectionView } from './hooks/use-library-selection-view';
import { buildPhotoFilmstrip, filmstripKeyAction } from './photo-filmstrip-model';
import { buildViewportScene } from './viewport-scene-model';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ITEM = '00000000-0000-4000-8000-000000000002';
const ROOT = '00000000-0000-4000-8000-000000000003';
const LOCATION = '00000000-0000-4000-8000-000000000004';
const CONTENT = '00000000-0000-4000-8000-000000000005';
const OTHER_ROOT = '00000000-0000-4000-8000-000000000006';
const OTHER_LOCATION = '00000000-0000-4000-8000-000000000007';
const item: SourceQueryItem = {
  itemId: ITEM,
  asset: {
    assetId: CONTENT,
    rootId: ROOT,
    locationKey: LOCATION,
    layoutIndex: 0,
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 200,
    height: 100,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    canvasRect: null,
    previewCachePath: null,
  },
};
const context = {
  queryId: QUERY,
  revision: 7,
  filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
  sort: DEFAULT_BROWSE_SORT,
};
const sceneOptions = {
  catalogContext: null,
  sourceQueryContext: context,
  assets: sourceQueryDisplayAssets([item]),
  selectedItemIds: [ITEM],
  activeItemId: ITEM,
  cropPreview: null,
  totalAssets: 1,
  windowOffset: 0,
  windowLimit: 512,
};
const visibility = {
  visibleItemIds: [ITEM],
  overscanItemIds: [],
  sceneRevision: 1,
  viewportCssWidth: 800,
  viewportCssHeight: 600,
  dpiScale: 1,
};

describe('query display and resource identities at the frontend boundary', () => {
  it('sends a validated query scene with selection on the display ID and actual catalogue resources', () => {
    const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)(buildViewportScene(sceneOptions));
    expect(scene.sourceQueryContext?.queryId).toBe(QUERY);
    expect(scene.assets[0]).toMatchObject({
      itemId: ITEM,
      assetId: CONTENT,
      resource: { rootId: ROOT, locationKey: LOCATION },
      selected: true,
      active: true,
    });
    expect(item.asset.locationKey).toBe(LOCATION);
  });

  it('keeps a display selection when a deduplicated image changes its representative location', () => {
    const replacement = {
      ...item,
      asset: { ...item.asset, locationKey: OTHER_LOCATION, rootId: OTHER_ROOT },
    };
    const assets = sourceQueryDisplayAssets([replacement]);
    const selection = createLibrarySelectionView(assets, ITEM, [ITEM]);
    expect(selection.selectionFullyResident).toBe(true);
    expect(selection.selectedAsset).toMatchObject({
      assetId: CONTENT,
      rootId: OTHER_ROOT,
      locationKey: OTHER_LOCATION,
    });
    expect(buildViewportScene({ ...sceneOptions, assets }).assets[0]).toMatchObject({
      itemId: ITEM,
      resource: { rootId: OTHER_ROOT, locationKey: OTHER_LOCATION },
      active: true,
    });
  });

  it('resolves visible, compared and active photo display IDs to real preview jobs', () => {
    for (const mode of ['grid', 'compare', 'focus'] as const) {
      const candidates = buildPreviewCandidates(sceneOptions.assets, visibility, mode, ITEM, [ITEM]);
      expect(candidates.length).toBeGreaterThan(0);
      expect(
        candidates.every(({ asset }) => asset.assetId === CONTENT && asset.locationKey === LOCATION),
      ).toBe(true);
    }
    expect(
      buildPreviewCandidates(sceneOptions.assets, { ...visibility, visibleItemIds: [LOCATION] }),
    ).toEqual([]);
  });

  it('activates a photo rail display item while retaining its resource identity', () => {
    const strip = buildPhotoFilmstrip(sceneOptions.assets, 0);
    expect(strip[0]).toMatchObject({ itemId: ITEM, locationKey: LOCATION, selected: true });
    expect(
      filmstripKeyAction({ key: 'Enter', altKey: false, ctrlKey: false, metaKey: false }, strip, ITEM),
    ).toEqual({ kind: 'activate', itemId: ITEM });
  });

  it('refuses a query display image without its context and preserves legacy root selection', () => {
    expect(() => buildViewportScene({ ...sceneOptions, sourceQueryContext: null })).toThrow('portée native');
    expect(() =>
      buildViewportScene({
        ...sceneOptions,
        catalogContext: { rootId: ROOT, collectionId: null, ...context, folderPrefix: null },
      }),
    ).toThrow('seule portée');
    const legacy = buildViewportScene({
      ...sceneOptions,
      sourceQueryContext: null,
      assets: [item.asset],
      selectedItemIds: [LOCATION],
      activeItemId: LOCATION,
    });
    expect(legacy.assets[0]).toMatchObject({ itemId: LOCATION, active: true, selected: true });
    expect(legacy.assets[0]?.resource).toBeUndefined();
  });
});

it('opens documents with native context only and rejects competing source scopes', () => {
  const options = {
    boardContext: { boardId: QUERY, revision: 3 },
    catalogContext: null,
    assets: [item.asset],
    selectedItemIds: [LOCATION],
    activeItemId: LOCATION,
    cropPreview: null,
    totalAssets: 1,
    windowOffset: 20,
    windowLimit: 32,
  };
  const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)(buildViewportScene(options));
  expect(scene.assets).toEqual([]);
  expect(scene.boardContext).toEqual(options.boardContext);
  expect(scene.windowOffset).toBe(0);
  expect(() =>
    buildViewportScene({
      ...options,
      sourceQueryContext: {
        queryId: QUERY,
        revision: 3,
        filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
        sort: DEFAULT_BROWSE_SORT,
      },
    }),
  ).toThrow(/seule portée/);
});
