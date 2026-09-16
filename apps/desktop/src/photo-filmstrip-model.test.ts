import { describe, expect, it } from 'vitest';

import { buildPhotoFilmstrip } from './photo-filmstrip-model';

function asset(layoutIndex: number, fileName = `image-${layoutIndex}.png`) {
  return {
    locationKey: `location-${layoutIndex}`,
    fileName,
    layoutIndex,
  };
}

describe('buildPhotoFilmstrip', () => {
  it('returns an empty strip without a selected index', () => {
    expect(buildPhotoFilmstrip([asset(0), asset(1)], null)).toEqual([]);
  });

  it('keeps loaded neighbours around the current photo and marks the selection', () => {
    const items = buildPhotoFilmstrip([asset(0), asset(2), asset(1), asset(12)], 2, 1);
    expect(items).toEqual([
      { locationKey: 'location-1', fileName: 'image-1.png', layoutIndex: 1, selected: false },
      { locationKey: 'location-2', fileName: 'image-2.png', layoutIndex: 2, selected: true },
    ]);
  });

  it('omits assets outside the radius instead of inventing placeholders', () => {
    expect(buildPhotoFilmstrip([asset(0), asset(20)], 0, 2).map((item) => item.layoutIndex)).toEqual([0]);
  });
});
