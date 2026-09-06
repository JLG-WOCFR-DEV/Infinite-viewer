import type { BrowseClassificationFilter, GridDirection } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef } from 'react';

import { navigateViewportGrid, revealViewportItem } from '../services/viewport-service';
import { readBrowsePage } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import { FocusNavigationController } from './use-focus-navigation';

interface UseGridNavigationOptions {
  readonly rootId: string | null;
  readonly total: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly selectedLayoutIndex: number | null;
}

export function useGridNavigation({
  rootId,
  total,
  filter,
  collectionId,
  selectedLayoutIndex,
}: UseGridNavigationOptions): {
  readonly navigate: (direction: GridDirection, extend: boolean) => void;
} {
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const controllerRef = useRef<FocusNavigationController | null>(null);
  if (controllerRef.current === null) controllerRef.current = new FocusNavigationController();
  const controller = controllerRef.current;

  useEffect(() => {
    controller.syncTarget(selectedLayoutIndex);
  }, [controller, selectedLayoutIndex]);
  useEffect(
    () => controller.invalidate(selectedLayoutIndex),
    [collectionId, controller, rootId, selectedLayoutIndex],
  );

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
    [collectionId, controller, filter, rootId, selectLocation, selectedLayoutIndex, setFocusWindow, total],
  );

  const navigate = useCallback(
    (direction: GridDirection, extend: boolean) => {
      const currentItemId = useLibraryStore.getState().selectedLocationKey;
      void navigateViewportGrid({ direction, currentItemId })
        .then((result) => {
          if (result) {
            loadAndSelect(result.index, result.itemId, extend);
            return;
          }
          if (direction === 'first' || direction === 'last') {
            useLibraryStore
              .getState()
              .moveSelectionToBoundary(direction === 'first' ? 'first' : 'last', extend);
            return;
          }
          const delta = direction === 'previous' || direction === 'up' || direction === 'pageUp' ? -1 : 1;
          useLibraryStore.getState().moveSelection(delta, extend);
        })
        .catch((error: unknown) => {
          console.error('Grid navigation failed', error);
        });
    },
    [loadAndSelect],
  );

  return { navigate };
}
