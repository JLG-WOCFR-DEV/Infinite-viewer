import { browseItemId } from './browse-display-asset';

export const PHOTO_FILMSTRIP_RADIUS = 8;
export const PHOTO_FILMSTRIP_HEIGHT_PX = 68;
const THUMBNAIL_SCHEME = 'ivthumb';
const MAX_THUMBNAIL_EDGE = 640;
const MAX_THUMBNAIL_PATH_LENGTH = 512;
const SEGMENT = /^[A-Za-z0-9._-]+$/u;
/** Visible name of the Photo neighbour rail. Internal ids stay `filmstrip`. */
export const PHOTO_NEIGHBOUR_LABEL = 'Images voisines';

export function photoNeighbourToggleLabel(visible: boolean): string {
  return visible ? 'Masquer les images voisines' : 'Afficher les images voisines';
}

export interface PhotoFilmstripSource {
  readonly displayItemId?: string;
  readonly locationKey: string;
  readonly fileName: string;
  readonly layoutIndex: number;
  readonly previewCachePath?: string | null;
}

export interface PhotoFilmstripItem extends PhotoFilmstripSource {
  readonly itemId: string;
  readonly previewCachePath: string | null;
  readonly selected: boolean;
  readonly thumbnailSrc: string | null;
}

/** Where the rail may ask for a thumbnail. The browser shell has no cache protocol. */
export type ThumbnailPlatform = 'browser' | 'scheme' | 'windows';

/**
 * Cache-relative browse preview, for example `ab/cd/hash/g0001/decoder-2/srgb/thumbnail/lod-160.rgba`.
 * Source paths, absolute paths, older decoder revisions and anything outside that shape are refused.
 */
export function acceptedPreviewRelativePath(path: string | null | undefined): string | null {
  if (typeof path !== 'string' || path.length === 0 || path.length > MAX_THUMBNAIL_PATH_LENGTH) return null;
  const relative = path.replaceAll('\\', '/');
  if (
    relative.startsWith('/') ||
    relative.includes('..') ||
    relative.includes('\0') ||
    relative.includes('%') ||
    relative.includes(':') ||
    relative.includes('?')
  ) {
    return null;
  }
  const parts = relative.split('/');
  const file = parts.at(-1);
  const folder = parts.at(-2);
  if (!file || folder !== 'thumbnail') return null;
  const edge = /^lod-(\d+)\.rgba$/u.exec(file);
  const lod = edge?.[1] === undefined ? Number.NaN : Number(edge[1]);
  if (!Number.isInteger(lod) || lod < 1 || lod > MAX_THUMBNAIL_EDGE) return null;
  const prefix = parts.slice(0, -2);
  if (
    prefix.length === 0 ||
    !prefix.includes('decoder-2') ||
    prefix.some((part) => part === '.' || part === '..' || !SEGMENT.test(part))
  ) {
    return null;
  }
  return parts.join('/');
}

/** Protocol URL for a validated cache preview. Missing and unsafe paths stay unnamed cells. */
export function neighbourThumbnailUrl(
  path: string | null | undefined,
  platform: ThumbnailPlatform,
): string | null {
  const relative = acceptedPreviewRelativePath(path);
  if (!relative || platform === 'browser') return null;
  const encoded = relative
    .split('/')
    .map((part) => encodeURIComponent(part))
    .join('/');
  return platform === 'windows'
    ? `http://${THUMBNAIL_SCHEME}.localhost/${encoded}`
    : `${THUMBNAIL_SCHEME}://localhost/${encoded}`;
}

export function currentThumbnailPlatform(isTauri: boolean, platform: string): ThumbnailPlatform {
  if (!isTauri) return 'browser';
  return platform.startsWith('Win') ? 'windows' : 'scheme';
}

export function buildPhotoFilmstrip(
  assets: ReadonlyArray<PhotoFilmstripSource>,
  selectedLayoutIndex: number | null,
  radius = PHOTO_FILMSTRIP_RADIUS,
  platform: ThumbnailPlatform = 'browser',
): ReadonlyArray<PhotoFilmstripItem> {
  if (selectedLayoutIndex === null || radius < 0) return [];
  const minimum = selectedLayoutIndex - radius;
  const maximum = selectedLayoutIndex + radius;
  return assets
    .filter((asset) => asset.layoutIndex >= minimum && asset.layoutIndex <= maximum)
    .toSorted((left, right) => left.layoutIndex - right.layoutIndex)
    .map((asset) => ({
      locationKey: asset.locationKey,
      itemId: browseItemId(asset),
      fileName: asset.fileName,
      layoutIndex: asset.layoutIndex,
      previewCachePath: asset.previewCachePath ?? null,
      selected: asset.layoutIndex === selectedLayoutIndex,
      thumbnailSrc: neighbourThumbnailUrl(asset.previewCachePath, platform),
    }));
}

export interface FilmstripKey {
  readonly key: string;
  readonly altKey: boolean;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
}

export type FilmstripKeyAction =
  | { readonly kind: 'move'; readonly itemId: string }
  | { readonly kind: 'activate'; readonly itemId: string }
  | { readonly kind: 'exit' }
  /** The rail owns the key but the cursor does not change. */
  | { readonly kind: 'consume' };

/**
 * Keyboard inside the neighbour rail. Arrows move a cursor that is not the
 * shown photo; Enter or Space shows it. Escape leaves the rail. Tab is not
 * consumed, so focus can return to the rest of the window.
 */
export function filmstripKeyAction(
  key: FilmstripKey,
  items: ReadonlyArray<{ readonly itemId: string }>,
  cursorItemId: string | null,
): FilmstripKeyAction | null {
  if (key.altKey || key.ctrlKey || key.metaKey || items.length === 0) return null;
  const current = items.findIndex((item) => item.itemId === cursorItemId);
  const index = current === -1 ? 0 : current;
  const moveTo = (next: number): FilmstripKeyAction => {
    const clamped = Math.min(items.length - 1, Math.max(0, next));
    const itemId = items[clamped]?.itemId;
    if (!itemId || clamped === index) return { kind: 'consume' };
    return { kind: 'move', itemId };
  };
  switch (key.key) {
    case 'ArrowLeft':
    case 'ArrowUp':
      return moveTo(index - 1);
    case 'ArrowRight':
    case 'ArrowDown':
      return moveTo(index + 1);
    case 'Home':
      return moveTo(0);
    case 'End':
      return moveTo(items.length - 1);
    case 'Enter':
    case ' ':
      return items[index] ? { kind: 'activate', itemId: items[index].itemId } : { kind: 'consume' };
    case 'Escape':
      return { kind: 'exit' };
    default:
      return null;
  }
}

/** While the rail is focused, keep a cursor that can differ from the shown photo. */
export function resolveFilmstripCursor(
  items: ReadonlyArray<{ readonly itemId: string }>,
  cursorItemId: string | null,
  selectedItemId: string | null,
  retainCursor: boolean,
): string | null {
  if (retainCursor && cursorItemId && items.some((item) => item.itemId === cursorItemId)) {
    return cursorItemId;
  }
  if (selectedItemId && items.some((item) => item.itemId === selectedItemId)) {
    return selectedItemId;
  }
  return items[0]?.itemId ?? null;
}

/** Smooth scrolling is only for a single pointer or key change, never a held key or reduced motion. */
export function filmstripScrollBehavior(reducedMotion: boolean, repeating: boolean): ScrollBehavior {
  return reducedMotion || repeating ? 'auto' : 'smooth';
}

/** Horizontal scroll that centers an item inside the rail and does not move the page. */
export function centeredFilmstripScroll(
  scroller: { readonly clientWidth: number; readonly scrollWidth: number },
  item: { readonly offsetLeft: number; readonly offsetWidth: number },
): number {
  const max = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
  const centered = item.offsetLeft - (scroller.clientWidth - item.offsetWidth) / 2;
  return Math.min(max, Math.max(0, centered));
}
