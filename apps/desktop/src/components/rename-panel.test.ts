import { describe, expect, it } from 'vitest';

import { calculateRenamePreviewWindow } from './rename-panel';

describe('rename preview virtualization', () => {
  it('keeps a ten-thousand-entry preview bounded around the visible rows', () => {
    const window = calculateRenamePreviewWindow(10_000, 5_000 * 44);

    expect(window).toEqual({
      start: 4_995,
      end: 5_011,
      paddingTop: 219_780,
      paddingBottom: 219_516,
    });
    expect(window.end - window.start).toBeLessThanOrEqual(16);
  });

  it('clamps empty and negative inputs without creating spacer height', () => {
    expect(calculateRenamePreviewWindow(-1, -100)).toEqual({
      start: 0,
      end: 0,
      paddingTop: 0,
      paddingBottom: 0,
    });
  });
});
