import type { LayoutMode } from '@infinite-viewer/contracts';

export const PHOTO_BACKGROUNDS = ['theme', 'black', 'checker'] as const;
export type PhotoBackground = (typeof PHOTO_BACKGROUNDS)[number];

export const DEFAULT_PHOTO_BACKGROUND: PhotoBackground = 'theme';

export const PHOTO_BACKGROUND_LABELS: Readonly<Record<PhotoBackground, string>> = {
  theme: 'Thème',
  black: 'Noir',
  checker: 'Damier',
};

export function parsePhotoBackground(value: unknown): PhotoBackground {
  return value === 'black' || value === 'checker' ? value : DEFAULT_PHOTO_BACKGROUND;
}

export function nextPhotoBackground(current: PhotoBackground): PhotoBackground {
  const index = PHOTO_BACKGROUNDS.indexOf(current);
  return PHOTO_BACKGROUNDS[(index + 1) % PHOTO_BACKGROUNDS.length] ?? DEFAULT_PHOTO_BACKGROUND;
}

export function photoBackgroundApplies(layoutMode: LayoutMode): boolean {
  return layoutMode === 'focus' || layoutMode === 'compare';
}
