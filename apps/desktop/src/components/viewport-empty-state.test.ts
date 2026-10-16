import { EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { describeActiveBrowseFilter, resolveEmptyViewportKind } from './viewport-empty-state';

const idle = {
  rootId: null,
  catalogTotal: 0,
  filteredTotal: 0,
  collectionId: null,
  filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
};

describe('resolveEmptyViewportKind', () => {
  it('keeps an empty aggregate scope distinct from first launch without passing a query ID as a root', () => {
    expect(resolveEmptyViewportKind({ ...idle, sourceQueryId: 'query' })).toBe('empty-sources');
    expect(
      resolveEmptyViewportKind({
        ...idle,
        sourceQueryId: 'query',
        catalogTotal: 12,
        filter: { ...idle.filter, favoriteOnly: true },
      }),
    ).toBe('no-results');
  });
  it('keeps first launch, empty folder, empty collection and filtered-out results distinct', () => {
    expect(resolveEmptyViewportKind(idle)).toBe('home');
    expect(resolveEmptyViewportKind({ ...idle, rootId: 'root', catalogTotal: 0, filteredTotal: 0 })).toBe(
      'empty-folder',
    );
    expect(
      resolveEmptyViewportKind({
        ...idle,
        rootId: 'root',
        catalogTotal: 12,
        filteredTotal: 0,
        collectionId: 'col',
      }),
    ).toBe('empty-collection');
    expect(
      resolveEmptyViewportKind({
        ...idle,
        rootId: 'root',
        catalogTotal: 12,
        filteredTotal: 0,
        filter: { ...EMPTY_BROWSE_CLASSIFICATION_FILTER, favoriteOnly: true },
      }),
    ).toBe('no-results');
    expect(
      resolveEmptyViewportKind({ ...idle, rootId: 'root', catalogTotal: 12, filteredTotal: 3 }),
    ).toBeNull();
  });

  it('names the active filter instead of suggesting a reimport', () => {
    expect(
      describeActiveBrowseFilter({
        ...EMPTY_BROWSE_CLASSIFICATION_FILTER,
        minimumRating: 4,
        favoriteOnly: true,
        label: 'red',
      }),
    ).toBe('4★ ou plus · favoris · étiquette red');
  });
});
