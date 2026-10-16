import { describe, expect, it } from 'vitest';

import { gridSnapshotMatchesOpenLibrary } from './grid-catalog-snapshot';

const resident = ['resident-0', 'resident-1'];

describe('grid catalog snapshot', () => {
  it('accepts the open library when a resident identity is in the native catalogue', () => {
    expect(
      gridSnapshotMatchesOpenLibrary(
        {
          total: 4,
          items: [
            { locationKey: 'resident-1' },
            { locationKey: 'later-2' },
            { locationKey: 'later-3' },
            { locationKey: 'later-4' },
          ],
        },
        4,
        resident,
      ),
    ).toBe(true);
  });

  it('rejects a previous library that happens to have the same count', () => {
    expect(
      gridSnapshotMatchesOpenLibrary(
        {
          total: 2,
          items: [{ locationKey: 'previous-0' }, { locationKey: 'previous-1' }],
        },
        2,
        resident,
      ),
    ).toBe(false);
  });

  it('rejects an empty resident page and a partial item list', () => {
    expect(
      gridSnapshotMatchesOpenLibrary({ total: 2, items: [{ locationKey: 'resident-0' }] }, 2, resident),
    ).toBe(false);
    expect(
      gridSnapshotMatchesOpenLibrary(
        { total: 2, items: [{ locationKey: 'resident-0' }, { locationKey: 'resident-1' }] },
        2,
        [],
      ),
    ).toBe(false);
  });
});
