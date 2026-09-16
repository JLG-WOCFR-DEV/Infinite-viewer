import { describe, expect, it } from 'vitest';

import {
  PHOTO_HISTOGRAM_VIEW_HEIGHT,
  hasPhotoHistogram,
  histogramBarHeights,
  histogramPolyline,
} from './photo-histogram-model';

const emptyChannel = Array.from({ length: 8 }, () => 0);

describe('photo histogram chrome model', () => {
  it('hides empty or mismatched bin arrays', () => {
    expect(hasPhotoHistogram(null)).toBe(false);
    expect(
      hasPhotoHistogram({
        luma: emptyChannel,
        red: emptyChannel,
        green: emptyChannel,
        blue: emptyChannel,
      }),
    ).toBe(false);
    expect(
      hasPhotoHistogram({
        luma: [1, 2],
        red: [1],
        green: [1, 2],
        blue: [1, 2],
      }),
    ).toBe(false);
    expect(
      hasPhotoHistogram({
        luma: [0, 4, 0],
        red: [0, 0, 0],
        green: [0, 0, 0],
        blue: [0, 0, 0],
      }),
    ).toBe(true);
  });

  it('normalizes bars and a polyline without leaking pixel values', () => {
    expect(histogramBarHeights([0, 10, 5], PHOTO_HISTOGRAM_VIEW_HEIGHT)).toEqual([
      0,
      PHOTO_HISTOGRAM_VIEW_HEIGHT,
      18,
    ]);
    expect(histogramPolyline([0, 10], 10, 10)).toBe('M0.00,10.00 L10.00,0.00');
  });
});
