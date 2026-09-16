import type { BrowseClassificationFilter, BrowseSort, GridDirection } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useState } from 'react';

import { navigateViewportGrid, revealViewportItem } from '../services/viewport-service';
import { readBrowsePage } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import { createGridNavigationQueue } from './grid-navigation-queue';
import { FocusNavigationController } from './use-focus-navigation';

interface UseGridNavigationOptions {
  readonly rootId: string | null;
  readonly total: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly sort: BrowseSort;
  readonly folderPrefix: string | null;
  readonly selectedLayoutIndex: number | null;
}

export function useGridNavigation({
  rootId,
  total,
  filter,
  collectionId,
  sort,
  folderPrefix,
  selectedLayoutIndex,
}: UseGridNavigationOptions): {
  readonly navigate: (direction: GridDirection, extend: boolean) => void;
} {
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const [controller] = useState(() => new FocusNavigationController());
  const [queue] = useState(() => createGridNavigationQueue());

  useEffect(() => {
    controller.syncTarget(selectedLayoutIndex);
  }, [controller, selectedLayoutIndex]);
  useEffect(
    () => controller.invalidate(selectedLayoutIndex),
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- collectionId/folderPrefix/rootId invalidate in-flight grid navigation; invalidate() reads the current index, not those identities.
    [collectionId, controller, folderPrefix, rootId, selectedLayoutIndex, sort],
  );
  useEffect(() => {
    queue.reset(useLibraryStore.getState().selectedLocationKey);
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- collectionId/filter/folderPrefix/rootId/sort reset the queued grid walk when the browse identity changes.
  }, [collectionId, filter, folderPrefix, queue, rootId, sort]);

  const loadAndSelect = useCallback(
    (index: number, locationKey: string, extend: boolean) => {
      selectLocation(locationKey, extend ? 'range' : 'replace');
      void revealViewportItem({ itemId: locationKey }).catch((error: unknown) => {
        console.error('Grid reveal failed', error);
      });
      void controller.navigateTo(index, {
        rootId,
        total,
        filter,
        collectionId,
        sort,
        folderPrefix,
        selectedIndex: selectedLayoutIndex,
        getCatalogRevision: () => useLibraryStore.getState().catalogRevision,
        findLoadedAsset: (layoutIndex) =>
          useLibraryStore.getState().assets.find((asset) => asset.layoutIndex === layoutIndex),
        readPage: readBrowsePage,
        onStart: () => undefined,
        onPage: setFocusWindow,
        onSelect: (key) => selectLocation(key, extend ? 'range' : 'replace'),
        onError: (message) => console.error(message),
      });
    },
    [
      collectionId,
      controller,
      filter,
      folderPrefix,
      rootId,
      selectLocation,
      selectedLayoutIndex,
      setFocusWindow,
      sort,
      total,
    ],
  );

  const navigate = useCallback(
    (direction: GridDirection, extend: boolean) => {
      queue.enqueue({
        direction,
        selectedLocationKey: useLibraryStore.getState().selectedLocationKey,
        navigateNative: navigateViewportGrid,
        onResult: (result) => {
          loadAndSelect(result.index, result.itemId, extend);
        },
        onFallback: () => {
          if (direction === 'first' || direction === 'last') {
            useLibraryStore
              .getState()
              .moveSelectionToBoundary(direction === 'first' ? 'first' : 'last', extend);
            return;
          }
          const delta = direction === 'previous' || direction === 'up' || direction === 'pageUp' ? -1 : 1;
          useLibraryStore.getState().moveSelection(delta, extend);
        },
        onError: (error: unknown) => {
          console.error('Grid navigation failed', error);
        },
      });
    },
    [loadAndSelect, queue],
  );

  return { navigate };
}
