import { describe, expect, it } from 'vitest';

import { createInputModalityTracker } from './input-modality';

describe('input modality', () => {
  it('starts on the pointer so the first click-driven move keeps its motion', () => {
    expect(createInputModalityTracker().current()).toBe('pointer');
  });

  it('follows the most recent keyboard or pointer action', () => {
    const tracker = createInputModalityTracker();
    tracker.observe('keydown');
    expect(tracker.current()).toBe('keyboard');
    tracker.observe('pointerdown');
    expect(tracker.current()).toBe('pointer');
    tracker.observe('keydown');
    tracker.observe('wheel');
    expect(tracker.current()).toBe('pointer');
  });

  it('ignores events that say nothing about the input device', () => {
    const tracker = createInputModalityTracker('keyboard');
    tracker.observe('focus');
    tracker.observe('pointermove');
    expect(tracker.current()).toBe('keyboard');
  });
});
