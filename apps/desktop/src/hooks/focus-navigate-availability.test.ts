import { describe, expect, it } from 'vitest';

import { resolveFocusNavigateAvailability } from './focus-navigate-availability';

describe('resolveFocusNavigateAvailability', () => {
  it('uses the viewer session flags when a folder session is open', () => {
    expect(
      resolveFocusNavigateAvailability({
        session: { canPrevious: false, canNext: true },
        activePosition: 0,
        activeTotal: 1,
      }),
    ).toEqual({ canPrevious: false, canNext: true });
  });

  it('disables both directions without an active image', () => {
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: null,
        activeTotal: 12,
      }),
    ).toEqual({ canPrevious: false, canNext: false });
  });

  it('bounds catalogue navigation to the first and last known positions', () => {
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: 0,
        activeTotal: 3,
      }),
    ).toEqual({ canPrevious: false, canNext: true });
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: 2,
        activeTotal: 3,
      }),
    ).toEqual({ canPrevious: true, canNext: false });
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: 0,
        activeTotal: 1,
      }),
    ).toEqual({ canPrevious: false, canNext: false });
  });
});
