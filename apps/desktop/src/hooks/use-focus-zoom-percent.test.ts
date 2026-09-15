import { describe, expect, it } from 'vitest';

import { formatZoomPercent } from './use-focus-zoom-percent';

describe('formatZoomPercent', () => {
  it('shows whole percents and keeps one decimal only for tiny scales', () => {
    expect(formatZoomPercent(100)).toBe('100 %');
    expect(formatZoomPercent(33.4)).toBe('33 %');
    expect(formatZoomPercent(266.6)).toBe('267 %');
    expect(formatZoomPercent(6.25)).toBe('6,3 %');
  });

  it('renders nothing for unknown or degenerate scales', () => {
    expect(formatZoomPercent(0)).toBe('');
    expect(formatZoomPercent(Number.NaN)).toBe('');
    expect(formatZoomPercent(-4)).toBe('');
  });
});
