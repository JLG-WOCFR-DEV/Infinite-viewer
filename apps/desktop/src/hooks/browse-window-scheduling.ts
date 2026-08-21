import type { ViewportPageWindow } from '@infinite-viewer/contracts';

export const BROWSE_WINDOW_PAGE_SIZE = 512;
export const BROWSE_WINDOW_MAX_PAGES = 2;
export const BROWSE_WINDOW_POLL_MS = 250;

export interface LoadedBrowseWindow {
  readonly offset: number;
  readonly limit: number;
}

export function browseWindowKey(window: Pick<ViewportPageWindow, 'offset' | 'limit' | 'total'>): string {
  return `${window.offset}:${window.limit}:${window.total}`;
}

export function shouldLoadBrowseWindow(target: ViewportPageWindow, loaded: LoadedBrowseWindow): boolean {
  return (
    target.virtualized &&
    target.total > 0 &&
    target.limit > 0 &&
    (target.offset !== loaded.offset || target.limit !== loaded.limit)
  );
}
