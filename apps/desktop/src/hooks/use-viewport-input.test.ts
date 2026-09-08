import { describe, expect, it } from 'vitest';

import { classifyWheelGesture, wheelZoomDeltaLog2 } from './use-viewport-input';

describe('viewport zoom preference', () => {
  it('scales wheel zoom while preserving the renderer safety clamp', () => {
    expect(wheelZoomDeltaLog2(-100, 0.5)).toBeCloseTo(0.125);
    expect(wheelZoomDeltaLog2(-100, 2)).toBeCloseTo(0.5);
    expect(wheelZoomDeltaLog2(-10_000, 2)).toBe(0.5);
    expect(wheelZoomDeltaLog2(10_000, 2)).toBe(-0.5);
  });
});

describe('classifyWheelGesture', () => {
  it('zooms a mouse wheel without Ctrl and keeps two-axis trackpad as pan', () => {
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 0, deltaY: 120, deltaMode: 0 }, 'auto')).toBe(
      'zoom',
    );
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 0, deltaY: 100, deltaMode: 0 }, 'auto')).toBe(
      'zoom',
    );
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 0, deltaY: 3, deltaMode: 1 }, 'auto')).toBe('zoom');
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 12, deltaY: -18, deltaMode: 0 }, 'auto')).toBe(
      'pan',
    );
    expect(classifyWheelGesture({ ctrlKey: true, deltaX: 0, deltaY: -8, deltaMode: 0 }, 'auto')).toBe('zoom');
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 0, deltaY: 120, deltaMode: 0 }, 'trackpad')).toBe(
      'pan',
    );
    expect(classifyWheelGesture({ ctrlKey: false, deltaX: 4, deltaY: -6, deltaMode: 0 }, 'mouse')).toBe(
      'zoom',
    );
  });
});
