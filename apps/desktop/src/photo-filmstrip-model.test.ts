import { describe, expect, it } from 'vitest';

import {
  acceptedPreviewRelativePath,
  buildPhotoFilmstrip,
  centeredFilmstripScroll,
  currentThumbnailPlatform,
  filmstripKeyAction,
  filmstripScrollBehavior,
  neighbourThumbnailUrl,
  photoNeighbourToggleLabel,
  resolveFilmstripCursor,
} from './photo-filmstrip-model';

const CACHED = 'ab/cd/deadbeef/g0001/decoder-2/srgb/thumbnail/lod-160.rgba';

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
      {
        locationKey: 'location-1',
        itemId: 'location-1',
        fileName: 'image-1.png',
        layoutIndex: 1,
        previewCachePath: null,
        selected: false,
        thumbnailSrc: null,
      },
      {
        locationKey: 'location-2',
        itemId: 'location-2',
        fileName: 'image-2.png',
        layoutIndex: 2,
        previewCachePath: null,
        selected: true,
        thumbnailSrc: null,
      },
    ]);
  });

  it('omits assets outside the radius instead of inventing placeholders', () => {
    expect(buildPhotoFilmstrip([asset(0), asset(20)], 0, 2).map((item) => item.layoutIndex)).toEqual([0]);
  });

  it('keeps the filename when the cache path is missing or unsafe', () => {
    const missing = buildPhotoFilmstrip([asset(0)], 0);
    expect(missing[0]?.thumbnailSrc).toBeNull();
    const unsafe = buildPhotoFilmstrip(
      [{ ...asset(0), previewCachePath: '/Users/photo.jpg' }],
      0,
      8,
      'scheme',
    );
    expect(unsafe[0]?.fileName).toBe('image-0.png');
    expect(unsafe[0]?.thumbnailSrc).toBeNull();
  });

  it('points a native rail at the validated cache preview only', () => {
    const items = buildPhotoFilmstrip([{ ...asset(0), previewCachePath: CACHED }], 0, 8, 'scheme');
    expect(items[0]?.thumbnailSrc).toBe(`ivthumb://localhost/${CACHED}`);
    expect(neighbourThumbnailUrl(CACHED, 'windows')).toBe(`http://ivthumb.localhost/${CACHED}`);
    expect(neighbourThumbnailUrl(CACHED, 'browser')).toBeNull();
  });
});

describe('filmstrip thumbnail paths', () => {
  it('accepts a cache-relative browse preview and refuses everything else', () => {
    expect(acceptedPreviewRelativePath(CACHED)).toBe(CACHED);
    expect(acceptedPreviewRelativePath(CACHED.replaceAll('/', '\\'))).toBe(CACHED);
    for (const path of [
      '../thumbnail/lod-160.rgba',
      '/Users/photo.jpg',
      'ab/cd/thumbnail/lod-160.webp',
      'ab/cd/focus-preview/lod-160.rgba',
      'thumbnail/lod-160.rgba',
      'ab/cd/thumbnail/lod-0.rgba',
      'ab/cd/thumbnail/lod-641.rgba',
      'ab/../../thumbnail/lod-160.rgba',
      CACHED.replace('/decoder-2/', '/decoder-1/'),
    ]) {
      expect(acceptedPreviewRelativePath(path)).toBeNull();
    }
    expect(currentThumbnailPlatform(false, 'MacIntel')).toBe('browser');
    expect(currentThumbnailPlatform(true, 'MacIntel')).toBe('scheme');
    expect(currentThumbnailPlatform(true, 'Win32')).toBe('windows');
  });
});

const keys = [{ itemId: 'a' }, { itemId: 'b' }, { itemId: 'c' }];
const plain = { altKey: false, ctrlKey: false, metaKey: false };

describe('filmstrip keyboard', () => {
  it('moves a cursor without wrapping and leaves Tab to the rest of the window', () => {
    expect(filmstripKeyAction({ ...plain, key: 'ArrowRight' }, keys, 'a')).toEqual({
      kind: 'move',
      itemId: 'b',
    });
    expect(filmstripKeyAction({ ...plain, key: 'ArrowLeft' }, keys, 'a')).toEqual({ kind: 'consume' });
    expect(filmstripKeyAction({ ...plain, key: 'End' }, keys, 'a')).toEqual({
      kind: 'move',
      itemId: 'c',
    });
    expect(filmstripKeyAction({ ...plain, key: 'Home' }, keys, 'c')).toEqual({
      kind: 'move',
      itemId: 'a',
    });
    expect(filmstripKeyAction({ ...plain, key: 'Tab' }, keys, 'b')).toBeNull();
    expect(filmstripKeyAction({ ...plain, key: 'ArrowRight', metaKey: true }, keys, 'a')).toBeNull();
  });

  it('activates the cursor photo and exits on Escape', () => {
    expect(filmstripKeyAction({ ...plain, key: 'Enter' }, keys, 'b')).toEqual({
      kind: 'activate',
      itemId: 'b',
    });
    expect(filmstripKeyAction({ ...plain, key: ' ' }, keys, 'c')).toEqual({
      kind: 'activate',
      itemId: 'c',
    });
    expect(filmstripKeyAction({ ...plain, key: 'Escape' }, keys, 'b')).toEqual({ kind: 'exit' });
  });

  it('keeps the cursor while the rail is focused and follows the photo otherwise', () => {
    expect(resolveFilmstripCursor(keys, 'c', 'a', true)).toBe('c');
    expect(resolveFilmstripCursor(keys, 'c', 'a', false)).toBe('a');
    expect(resolveFilmstripCursor(keys, 'missing', 'b', true)).toBe('b');
  });

  it('scrolls instantly for a held key or reduced motion, and only inside the rail', () => {
    expect(filmstripScrollBehavior(false, false)).toBe('smooth');
    expect(filmstripScrollBehavior(true, false)).toBe('auto');
    expect(filmstripScrollBehavior(false, true)).toBe('auto');
    expect(
      centeredFilmstripScroll({ clientWidth: 100, scrollWidth: 400 }, { offsetLeft: 180, offsetWidth: 40 }),
    ).toBe(150);
    expect(
      centeredFilmstripScroll({ clientWidth: 100, scrollWidth: 120 }, { offsetLeft: 0, offsetWidth: 40 }),
    ).toBe(0);
  });

  it('names the preference after neighbouring photos', () => {
    expect(photoNeighbourToggleLabel(true)).toBe('Masquer les images voisines');
    expect(photoNeighbourToggleLabel(false)).toBe('Afficher les images voisines');
  });
});
