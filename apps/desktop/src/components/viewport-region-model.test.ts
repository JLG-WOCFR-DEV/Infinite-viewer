import { describe, expect, it } from 'vitest';

import {
  clampedDpiScale,
  ECO_MAX_DPI_SCALE,
  MIN_DPI_SCALE,
  STANDARD_MAX_DPI_SCALE,
} from './viewport-region-model';

describe('clampedDpiScale', () => {
  it('caps standard mode at 2x and eco mode at 1.5x', () => {
    expect(clampedDpiScale(3, 'standard')).toBe(STANDARD_MAX_DPI_SCALE);
    expect(clampedDpiScale(2, 'standard')).toBe(2);
    expect(clampedDpiScale(1.25, 'standard')).toBe(1.25);

    expect(clampedDpiScale(3, 'eco')).toBe(ECO_MAX_DPI_SCALE);
    expect(clampedDpiScale(2, 'eco')).toBe(ECO_MAX_DPI_SCALE);
    expect(clampedDpiScale(1, 'eco')).toBe(1);
  });

  it('guards lower bounds and non-finite ratios', () => {
    expect(clampedDpiScale(0, 'standard')).toBe(MIN_DPI_SCALE);
    expect(clampedDpiScale(-2, 'eco')).toBe(MIN_DPI_SCALE);
    expect(clampedDpiScale(Number.NaN, 'standard')).toBe(1);
    expect(clampedDpiScale(Number.POSITIVE_INFINITY, 'eco')).toBe(1);
  });
});
