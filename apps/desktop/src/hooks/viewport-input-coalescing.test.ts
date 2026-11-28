import { describe, expect, it } from 'vitest';

import { coalesceViewportInputEvents } from './viewport-input-coalescing';

describe('viewport input coalescing', () => {
  it('preserves semantic pointer boundaries', () => {
    const result = coalesceViewportInputEvents([
      { type: 'pointerDown', x: 1, y: 2 },
      { type: 'pointerMove', x: 2, y: 3, dtMs: 4 },
      { type: 'pointerMove', x: 5, y: 8, dtMs: 6 },
      { type: 'pointerUp' },
    ]);
    expect(result).toEqual([
      { type: 'pointerDown', x: 1, y: 2 },
      { type: 'pointerMove', x: 5, y: 8, dtMs: 10 },
      { type: 'pointerUp' },
    ]);
  });

  it('keeps only the latest hover position and one leave', () => {
    expect(
      coalesceViewportInputEvents([
        { type: 'pointerHover', x: 1, y: 1 },
        { type: 'pointerHover', x: 4, y: 6 },
        { type: 'pointerLeave' },
        { type: 'pointerLeave' },
        { type: 'pointerHover', x: 9, y: 9 },
      ]),
    ).toEqual([
      { type: 'pointerHover', x: 4, y: 6 },
      { type: 'pointerLeave' },
      { type: 'pointerHover', x: 9, y: 9 },
    ]);
  });

  it('sums consecutive pan, zoom and animation ticks', () => {
    expect(
      coalesceViewportInputEvents([
        { type: 'scrollPan', deltaX: 2, deltaY: 4 },
        { type: 'scrollPan', deltaX: -1, deltaY: 3 },
        { type: 'zoom', x: 10, y: 20, deltaLog2: 0.1 },
        { type: 'zoom', x: 12, y: 22, deltaLog2: -0.04 },
        { type: 'tick', dtMs: 8 },
        { type: 'tick', dtMs: 9 },
      ]),
    ).toEqual([
      { type: 'scrollPan', deltaX: 1, deltaY: 7 },
      { type: 'zoom', x: 12, y: 22, deltaLog2: 0.060000000000000005 },
      { type: 'tick', dtMs: 17 },
    ]);
  });
});
