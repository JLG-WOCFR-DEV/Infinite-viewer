import { describe, expect, it } from 'vitest';

import {
  displayedLibrarySearch,
  IDLE_SEARCH_STATE,
  librarySearchRequestKey,
  type LibrarySearchState,
} from './use-library-search';

const SUCCESS: LibrarySearchState = {
  status: 'success',
  page: { rootId: 'root', query: 'sky', offset: 0, total: 0, assets: [] },
  error: null,
};

describe('librarySearchRequestKey', () => {
  it('stays idle until a ready root has a query of at least two characters', () => {
    expect(librarySearchRequestKey(true, 'root', 's', 1)).toBeNull();
    expect(librarySearchRequestKey(false, 'root', 'sky', 1)).toBeNull();
    expect(librarySearchRequestKey(true, null, 'sky', 1)).toBeNull();
    expect(librarySearchRequestKey(true, 'root', ' sky ', 4)).toBe(JSON.stringify(['root', 'sky', 4]));
  });

  it('includes catalogRevision so a library mutation invalidates the request', () => {
    expect(librarySearchRequestKey(true, 'root', 'sky', 1)).not.toBe(
      librarySearchRequestKey(true, 'root', 'sky', 2),
    );
  });
});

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
});
