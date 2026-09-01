import { describe, expect, it } from 'vitest';

import { wheelZoomDeltaLog2 } from './use-viewport-input';

describe('viewport zoom preference', () => {
  it('scales wheel zoom while preserving the renderer safety clamp', () => {
    expect(wheelZoomDeltaLog2(-100, 0.5)).toBeCloseTo(0.125);
    expect(wheelZoomDeltaLog2(-100, 2)).toBeCloseTo(0.5);
    expect(wheelZoomDeltaLog2(-10_000, 2)).toBe(0.5);
    expect(wheelZoomDeltaLog2(10_000, 2)).toBe(-0.5);
  });
});
