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

  it('enables both directions when catalogue wrap is on and the folder has more than one image', () => {
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: 0,
        activeTotal: 3,
        wrap: true,
      }),
    ).toEqual({ canPrevious: true, canNext: true });
    expect(
      resolveFocusNavigateAvailability({
        session: null,
        activePosition: 0,
        activeTotal: 1,
        wrap: true,
      }),
    ).toEqual({ canPrevious: false, canNext: false });
  });

  it('trusts the viewer session flags even when wrap is requested in the chrome', () => {
    expect(
      resolveFocusNavigateAvailability({
        session: { canPrevious: false, canNext: false },
        activePosition: 0,
        activeTotal: 3,
        wrap: true,
      }),
    ).toEqual({ canPrevious: false, canNext: false });
  });
});
