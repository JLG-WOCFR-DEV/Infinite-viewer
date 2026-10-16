import type { ViewportPageWindow } from '@infinite-viewer/contracts';

export const BROWSE_WINDOW_PAGE_SIZE = 512;
export const BROWSE_WINDOW_MAX_PAGES = 2;
export const BROWSE_WINDOW_POLL_MS = 250;

export interface LoadedBrowseWindow {
  readonly offset: number;
  readonly limit: number;
  readonly total: number;
}

export function browseWindowKey(window: Pick<ViewportPageWindow, 'offset' | 'limit' | 'total'>): string {
  return `${window.offset}:${window.limit}:${window.total}`;
}

export function shouldLoadBrowseWindow(target: ViewportPageWindow, loaded: LoadedBrowseWindow): boolean {
  // The native catalogue changes asynchronously; an old total can address an empty page in the new result.
  return (
    target.virtualized &&
    target.total === loaded.total &&
    target.total > 0 &&
    target.limit > 0 &&
    (target.offset !== loaded.offset || target.limit !== loaded.limit)
  );
}
