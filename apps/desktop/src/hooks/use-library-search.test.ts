import type { BrowseAsset } from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT, EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  DEFAULT_LIBRARY_SEARCH_SCOPE,
  displayedLibrarySearch,
  effectiveLibrarySearchScope,
  IDLE_SEARCH_STATE,
  librarySearchRequestKey,
  patchSearchPreview,
  searchResultIsCurrent,
  type LibrarySearchScope,
  type LibrarySearchState,
} from './use-library-search';

const SUCCESS: LibrarySearchState = {
  status: 'success',
  page: { rootId: 'root', query: 'sky', offset: 0, total: 0, contextTotal: 0, assets: [] },
  error: null,
  responseKey: JSON.stringify([
    'root',
    'sky',
    1,
    'active',
    EMPTY_BROWSE_CLASSIFICATION_FILTER,
    null,
    null,
    DEFAULT_BROWSE_SORT,
  ]),
};

const ACTIVE_FAVORITES: LibrarySearchScope = {
  kind: 'active',
  filter: { minimumRating: null, favoriteOnly: true, label: null },
  collectionId: '00000000-0000-4000-8000-000000000010',
  folderPrefix: 'trip',
  sort: { field: 'name', direction: 'desc' },
};

describe('librarySearchRequestKey', () => {
  it('stays idle until a ready root has a query of at least two characters', () => {
    expect(librarySearchRequestKey(true, 'root', 's', 1)).toBeNull();
    expect(librarySearchRequestKey(false, 'root', 'sky', 1)).toBeNull();
    expect(librarySearchRequestKey(true, null, 'sky', 1)).toBeNull();
    expect(librarySearchRequestKey(true, 'root', ' sky ', 4)).toBe(
      JSON.stringify([
        'root',
        'sky',
        4,
        'active',
        EMPTY_BROWSE_CLASSIFICATION_FILTER,
        null,
        null,
        DEFAULT_BROWSE_SORT,
      ]),
    );
  });

  it('includes catalogRevision so a library mutation invalidates the request', () => {
    expect(librarySearchRequestKey(true, 'root', 'sky', 1)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 2),
    );
  });

  it('changes when the view scope, filters, collection, folder or sort change', () => {
    const active = librarySearchRequestKey(true, 'root', 'sky', 1, ACTIVE_FAVORITES);
    const library = librarySearchRequestKey(true, 'root', 'sky', 1, { ...ACTIVE_FAVORITES, kind: 'library' });
    expect(active).not.toBe(library);
    expect(librarySearchRequestKey(true, 'root', 'sky', 1, ACTIVE_FAVORITES)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 1, {
        ...ACTIVE_FAVORITES,
        filter: { ...ACTIVE_FAVORITES.filter, favoriteOnly: false },
      }),
    );
    expect(librarySearchRequestKey(true, 'root', 'sky', 1, ACTIVE_FAVORITES)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 1, { ...ACTIVE_FAVORITES, collectionId: null }),
    );
    expect(librarySearchRequestKey(true, 'root', 'sky', 1, ACTIVE_FAVORITES)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 1, { ...ACTIVE_FAVORITES, folderPrefix: null }),
    );
    expect(librarySearchRequestKey(true, 'root', 'sky', 1, ACTIVE_FAVORITES)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 1, {
        ...ACTIVE_FAVORITES,
        sort: DEFAULT_BROWSE_SORT,
      }),
    );
  });

  it('ignores the active view filters when the scope is the whole library, except the current sort', () => {
    expect(effectiveLibrarySearchScope(ACTIVE_FAVORITES).kind).toBe('active');
    expect(effectiveLibrarySearchScope({ ...ACTIVE_FAVORITES, kind: 'library' })).toEqual({
      kind: 'library',
      filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
      collectionId: null,
      folderPrefix: null,
      sort: ACTIVE_FAVORITES.sort,
    });
    expect(librarySearchRequestKey(true, 'root', 'sky', 1, { ...ACTIVE_FAVORITES, kind: 'library' })).toBe(
      librarySearchRequestKey(true, 'root', 'sky', 1, {
        kind: 'library',
        filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
        collectionId: null,
        folderPrefix: 'elsewhere',
        sort: ACTIVE_FAVORITES.sort,
      }),
    );
  });
});

function searchAsset(layoutIndex: number): BrowseAsset {
  return {
    assetId: 'asset',
    locationKey: '00000000-0000-4000-8000-000000000099',
    layoutIndex,
    rootId: 'root',
    relativePath: 'sky.png',
    fileName: 'sky.png',
    mediaType: 'image/png',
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

describe('displayedLibrarySearch', () => {
  it('returns idle immediately when the query is too short, even if a previous page is cached', () => {
    expect(
      displayedLibrarySearch(null, {
        key: JSON.stringify(['root', 'sky', 1]),
        state: SUCCESS,
      }),
    ).toEqual(IDLE_SEARCH_STATE);
  });

  it('keeps the previous page while a new request is debounced', () => {
    expect(
      displayedLibrarySearch(JSON.stringify(['root', 'skies', 1]), {
        key: JSON.stringify(['root', 'sky', 1]),
        state: SUCCESS,
      }),
    ).toEqual(SUCCESS);
  });

  it('refuses a result whose response is stale or whose index is outside the navigable total', () => {
    const requestKey = librarySearchRequestKey(true, 'root', 'sky', 1, DEFAULT_LIBRARY_SEARCH_SCOPE);
    const current: LibrarySearchState = {
      status: 'success',
      responseKey: requestKey,
      error: null,
      page: {
        rootId: 'root',
        query: 'sky',
        offset: 0,
        total: 1,
        contextTotal: 100,
        assets: [searchAsset(42)],
      },
    };
    expect(searchResultIsCurrent(requestKey, current, searchAsset(42))).toBe(true);
    expect(searchResultIsCurrent(requestKey, current, searchAsset(100))).toBe(false);
    expect(
      searchResultIsCurrent(librarySearchRequestKey(true, 'root', 'sky', 2), current, searchAsset(42)),
    ).toBe(false);
    expect(searchResultIsCurrent(null, current, searchAsset(42))).toBe(false);
  });

  it('attaches a current decoder preview and ignores a stale cache path', () => {
    const requestKey = librarySearchRequestKey(true, 'root', 'sky', 1, DEFAULT_LIBRARY_SEARCH_SCOPE);
    const current = {
      key: requestKey ?? 'missing',
      state: {
        status: 'success' as const,
        responseKey: requestKey,
        error: null,
        page: {
          rootId: 'root',
          query: 'sky',
          offset: 0,
          total: 1,
          contextTotal: 100,
          assets: [searchAsset(42)],
        },
      },
    };
    const fresh = 'ab/cd/deadbeef/g0000/decoder-2/srgb/thumbnail/lod-160.rgba';
    const patched = patchSearchPreview(current, {
      assetId: 'asset',
      locationKey: '00000000-0000-4000-8000-000000000099',
      geometryRevision: 0,
      cachePath: fresh,
    });
    expect(patched?.state.page?.assets[0]?.previewCachePath).toBe(fresh);
    expect(
      patchSearchPreview(current, {
        assetId: 'asset',
        locationKey: '00000000-0000-4000-8000-000000000099',
        geometryRevision: 0,
        cachePath: fresh.replace('/decoder-2/', '/decoder-1/'),
      }),
    ).toBe(current);
    expect(
      patchSearchPreview(patched, {
        assetId: 'asset',
        locationKey: '00000000-0000-4000-8000-000000000099',
        geometryRevision: 1,
        cachePath: fresh,
      }),
    ).toBe(patched);
  });
});
