import type {
  BrowseClassificationFilter,
  BrowsePage,
  BrowseSort,
  LayoutMode,
} from '@infinite-viewer/contracts';
import { useEffect, useRef } from 'react';

import { readBrowsePage } from '../services/library-service';
import { readViewportPageWindow } from '../services/viewport-service';
import {
  BROWSE_WINDOW_MAX_PAGES,
  BROWSE_WINDOW_PAGE_SIZE,
  BROWSE_WINDOW_POLL_MS,
  browseWindowKey,
  shouldLoadBrowseWindow,
} from './browse-window-scheduling';

interface BrowsePageWindowOptions {
  readonly rootId: string | null;
  readonly total: number;
  readonly layoutMode: LayoutMode;
  readonly loadedOffset: number;
  readonly loadedLimit: number;
  readonly catalogRevision: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly sort: BrowseSort;
  readonly folderPrefix: string | null;
  readonly onPage: (page: BrowsePage, expectedCatalogRevision: number) => void;
}

export function useBrowsePageWindow({
  rootId,
  total,
  layoutMode,
  loadedOffset,
  loadedLimit,
  catalogRevision,
  filter,
  collectionId,
  sort,
  folderPrefix,
  onPage,
}: BrowsePageWindowOptions): void {
  const loadedRef = useRef({ offset: loadedOffset, limit: loadedLimit, total });
  const onPageRef = useRef(onPage);

  useEffect(() => {
    loadedRef.current = { offset: loadedOffset, limit: loadedLimit, total };
    onPageRef.current = onPage;
  }, [loadedLimit, loadedOffset, onPage, total]);

  useEffect(() => {
    if (!rootId || total === 0 || layoutMode === 'focus') return undefined;

    let cancelled = false;
    let windowPollInFlight = false;
    let pageGeneration = 0;
    let requestedKey: string | null = null;

    const poll = async () => {
      if (cancelled || windowPollInFlight) return;
      windowPollInFlight = true;
      try {
        const target = await readViewportPageWindow(BROWSE_WINDOW_PAGE_SIZE, BROWSE_WINDOW_MAX_PAGES);
        if (cancelled || !shouldLoadBrowseWindow(target, loadedRef.current)) return;

        const requestKey = browseWindowKey(target);
        if (requestKey === requestedKey) return;
        requestedKey = requestKey;
        const generation = ++pageGeneration;
        const expectedCatalogRevision = catalogRevision;
        void readBrowsePage(rootId, target.offset, target.limit, filter, collectionId, sort, folderPrefix)
          .then((page) => {
            if (cancelled || generation !== pageGeneration) return;
            onPageRef.current(page, expectedCatalogRevision);
          })
          .catch((error: unknown) => {
            if (generation === pageGeneration) requestedKey = null;
            if (!cancelled) console.error('Browse window loading failed', error);
          });
      } catch (error: unknown) {
        if (!cancelled) console.debug('Viewport page window is not ready yet', error);
      } finally {
        windowPollInFlight = false;
      }
    };

    void poll();
    const interval = window.setInterval(() => void poll(), BROWSE_WINDOW_POLL_MS);
    return () => {
      cancelled = true;
      pageGeneration += 1;
      window.clearInterval(interval);
    };
  }, [catalogRevision, collectionId, filter, folderPrefix, layoutMode, rootId, sort, total]);
}
