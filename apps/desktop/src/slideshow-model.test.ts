import { describe, expect, it } from 'vitest';

import {
  DEFAULT_SLIDESHOW_INTERVAL_MS,
  nextSlideshowIndex,
  parseSlideshowInterval,
  slideshowIntervalLabel,
} from './slideshow-model';

describe('slideshow model', () => {
  it('keeps only the offered intervals', () => {
    expect(parseSlideshowInterval(null)).toBe(DEFAULT_SLIDESHOW_INTERVAL_MS);
    expect(parseSlideshowInterval(5000)).toBe(5000);
    expect(parseSlideshowInterval(4000)).toBe(DEFAULT_SLIDESHOW_INTERVAL_MS);
    expect(slideshowIntervalLabel(3000)).toBe('3 s');
  });

  it('advances sequentially and stops at the end unless the folder wraps', () => {
    expect(nextSlideshowIndex({ currentIndex: 1, total: 4, wrap: false, shuffle: false })).toBe(2);
    expect(nextSlideshowIndex({ currentIndex: 3, total: 4, wrap: false, shuffle: false })).toBeNull();
    expect(nextSlideshowIndex({ currentIndex: 3, total: 4, wrap: true, shuffle: false })).toBe(0);
    expect(nextSlideshowIndex({ currentIndex: null, total: 4, wrap: false, shuffle: false })).toBe(0);
    expect(nextSlideshowIndex({ currentIndex: 0, total: 1, wrap: false, shuffle: false })).toBeNull();
  });

  it('picks another image when shuffled and never invents an index', () => {
    expect(
      nextSlideshowIndex({
        currentIndex: 2,
        total: 5,
        wrap: false,
        shuffle: true,
        random: () => 0,
      }),
    ).toBe(3);
    expect(
      nextSlideshowIndex({
        currentIndex: 2,
        total: 5,
        wrap: false,
        shuffle: true,
        random: () => 0.999,
      }),
    ).toBe(1);
    expect(nextSlideshowIndex({ currentIndex: 0, total: 1, wrap: true, shuffle: true })).toBe(0);
  });
});
