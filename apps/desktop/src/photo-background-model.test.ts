import { describe, expect, it } from 'vitest';

import {
  DEFAULT_PHOTO_BACKGROUND,
  nextPhotoBackground,
  parsePhotoBackground,
  photoBackgroundApplies,
} from './photo-background-model';

describe('photo-background-model', () => {
  it('defaults unknown values to the theme canvas', () => {
    expect(parsePhotoBackground(undefined)).toBe(DEFAULT_PHOTO_BACKGROUND);
    expect(parsePhotoBackground('purple')).toBe('theme');
    expect(parsePhotoBackground('black')).toBe('black');
    expect(parsePhotoBackground('checker')).toBe('checker');
  });

  it('cycles Theme → Noir → Damier for the palette', () => {
    expect(nextPhotoBackground('theme')).toBe('black');
    expect(nextPhotoBackground('black')).toBe('checker');
    expect(nextPhotoBackground('checker')).toBe('theme');
  });

  it('applies only behind Photo and Compare, not Grid or Canvas', () => {
    expect(photoBackgroundApplies('focus')).toBe(true);
    expect(photoBackgroundApplies('compare')).toBe(true);
    expect(photoBackgroundApplies('grid')).toBe(false);
    expect(photoBackgroundApplies('canvas')).toBe(false);
  });
});
