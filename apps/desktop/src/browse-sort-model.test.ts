import { DEFAULT_BROWSE_SORT } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  browseSortForRoot,
  nextBrowseSort,
  parseBrowseSort,
  parseBrowseSortByRoot,
} from './browse-sort-model';

describe('browse sort', () => {
  it('toggles the active field and starts dates from newest first', () => {
    expect(nextBrowseSort(DEFAULT_BROWSE_SORT, 'name')).toEqual({ field: 'name', direction: 'desc' });
    expect(nextBrowseSort(DEFAULT_BROWSE_SORT, 'captured')).toEqual({
      field: 'captured',
      direction: 'desc',
    });
    expect(nextBrowseSort({ field: 'rating', direction: 'desc' }, 'rating')).toEqual({
      field: 'rating',
      direction: 'asc',
    });
  });

  it('keeps one sort per source and rejects malformed persisted values', () => {
    const rootId = '00000000-0000-4000-8000-000000000001';
    const parsed = parseBrowseSortByRoot({
      [rootId]: { field: 'size', direction: 'desc' },
      bad: { field: 'path', direction: 'up' },
    });
    expect(parsed[rootId]).toEqual({ field: 'size', direction: 'desc' });
    expect(parseBrowseSort({ field: 'oops', direction: 'desc' })).toEqual(DEFAULT_BROWSE_SORT);
    expect(browseSortForRoot(parsed, rootId).field).toBe('size');
    expect(browseSortForRoot(parsed, null)).toEqual(DEFAULT_BROWSE_SORT);
  });
});
