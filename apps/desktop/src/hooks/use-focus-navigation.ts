import type {
  BrowseAsset,
  BrowseClassificationFilter,
  BrowsePage,
  BrowseSort,
} from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef, useState } from 'react';

import { readBrowsePage } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import { resolveFocusIndex } from './focus-navigate-availability';

const FOCUS_PAGE_LIMIT = 5;

export interface FocusPageRequest {
  readonly offset: number;
  readonly limit: number;
}

export function createFocusPageRequest(total: number, targetIndex: number): FocusPageRequest {
  const limit = Math.min(FOCUS_PAGE_LIMIT, Math.max(total, 0));
  const maximumOffset = Math.max(total - limit, 0);
  return {
    offset: Math.min(Math.max(targetIndex - Math.floor(limit / 2), 0), maximumOffset),
    limit,
  };
}

export interface FocusNavigationAttempt {
  readonly rootId: string | null;
  readonly total: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId?: string | null;
  readonly sort?: BrowseSort;
  readonly folderPrefix?: string | null;
  readonly selectedIndex: number | null;
  readonly wrap?: boolean;
  readonly getCatalogRevision: () => number;
  readonly findLoadedAsset: (layoutIndex: number) => BrowseAsset | undefined;
  readonly readPage: (
    rootId: string,
    offset: number,
    limit: number,
    filter: BrowseClassificationFilter,
    collectionId?: string | null,
    sort?: BrowseSort,
    folderPrefix?: string | null,
  ) => Promise<BrowsePage>;
  readonly onStart: () => void;
  readonly onPage: (page: BrowsePage, expectedCatalogRevision: number) => void;
  readonly onSelect: (locationKey: string) => void;
  readonly onError: (message: string) => void;
}

export class FocusNavigationController {
  private generation = 0;
  private targetIndex: number | null = null;

  syncTarget(layoutIndex: number | null): void {
    this.targetIndex = layoutIndex;
  }

  invalidate(layoutIndex: number | null): void {
    this.generation += 1;
    this.targetIndex = layoutIndex;
  }

  currentTarget(fallbackIndex: number | null): number | null {
    return this.targetIndex ?? fallbackIndex;
  }

  async navigateTo(requestedIndex: number, attempt: FocusNavigationAttempt): Promise<void> {
    if (!attempt.rootId || attempt.total <= 0) return;
    const targetIndex = resolveFocusIndex(requestedIndex, attempt.total, attempt.wrap ?? false);
    if (targetIndex === null) return;
    const generation = this.generation + 1;
    const expectedCatalogRevision = attempt.getCatalogRevision();
    this.generation = generation;
    this.targetIndex = targetIndex;
    attempt.onStart();

    const loaded = attempt.findLoadedAsset(targetIndex);
    if (loaded) {
      attempt.onSelect(loaded.locationKey);
      return;
    }

    const request = createFocusPageRequest(attempt.total, targetIndex);
    try {
      const page = await attempt.readPage(
        attempt.rootId,
        request.offset,
        request.limit,
        attempt.filter,
        attempt.collectionId,
        attempt.sort ?? DEFAULT_BROWSE_SORT,
        attempt.folderPrefix ?? null,
      );
      if (this.generation !== generation || attempt.getCatalogRevision() !== expectedCatalogRevision) return;
      attempt.onPage(page, expectedCatalogRevision);
      const target = page.assets.find((asset) => asset.layoutIndex === targetIndex);
      if (!target) {
        throw new Error(`L’image ${targetIndex + 1} n’est pas disponible dans le catalogue.`);
      }
      attempt.onSelect(target.locationKey);
    } catch (error: unknown) {
      if (this.generation !== generation) return;
      this.targetIndex = attempt.selectedIndex;
      attempt.onError(error instanceof Error ? error.message : String(error));
    }
  }
}

interface FocusNavigationError {
  readonly rootId: string;
  readonly message: string;
}

export interface UseFocusNavigationOptions {
  readonly rootId: string | null;
  readonly total: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly sort: BrowseSort;
  readonly folderPrefix: string | null;
  readonly selectedLayoutIndex: number | null;
  readonly wrap?: boolean;
}

export interface FocusNavigationState {
  readonly error: string | null;
  readonly navigate: (delta: number) => void;
  readonly navigateTo: (index: number) => void;
  readonly navigateBoundary: (boundary: 'first' | 'last') => void;
}

export function useFocusNavigation({
  rootId,
  total,
  filter,
  collectionId,
  sort,
  folderPrefix,
  selectedLayoutIndex,
  wrap = false,
}: UseFocusNavigationOptions): FocusNavigationState {
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const [failure, setFailure] = useState<FocusNavigationError | null>(null);
  const [controller] = useState(() => new FocusNavigationController());
  const selectedIndexRef = useRef(selectedLayoutIndex);

  useEffect(() => {
    selectedIndexRef.current = selectedLayoutIndex;
    controller.syncTarget(selectedLayoutIndex);
  }, [controller, selectedLayoutIndex]);
  useEffect(
    () => controller.invalidate(selectedIndexRef.current),
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- collectionId/rootId invalidate in-flight Photo navigation; the controller reads the latest selected index from the ref.
    [collectionId, controller, folderPrefix, rootId, sort],
  );

  const navigateTo = useCallback(
    (requestedIndex: number) =>
      controller.navigateTo(requestedIndex, {
        rootId,
        total,
        filter,
        collectionId,
        sort,
        folderPrefix,
        selectedIndex: selectedLayoutIndex,
        wrap,
        getCatalogRevision: () => useLibraryStore.getState().catalogRevision,
        findLoadedAsset: (layoutIndex) =>
          useLibraryStore.getState().assets.find((asset) => asset.layoutIndex === layoutIndex),
        readPage: readBrowsePage,
        onStart: () => setFailure(null),
        onPage: setFocusWindow,
        onSelect: (locationKey) => selectLocation(locationKey, 'replace'),
        onError: (message) => {
          if (rootId) setFailure({ rootId, message });
        },
      }),
    [
      collectionId,
      controller,
      filter,
      folderPrefix,
      rootId,
      sort,
      selectLocation,
      selectedLayoutIndex,
      setFocusWindow,
      total,
      wrap,
    ],
  );

  const navigate = useCallback(
    (delta: number) => {
      const currentIndex = controller.currentTarget(selectedLayoutIndex);
      if (currentIndex === null) return;
      void navigateTo(currentIndex + delta);
    },
    [controller, navigateTo, selectedLayoutIndex],
  );

  const navigateBoundary = useCallback(
    (boundary: 'first' | 'last') => {
      if (total <= 0) return;
      void navigateTo(boundary === 'first' ? 0 : total - 1);
    },
    [navigateTo, total],
  );

  return {
    error:
      failure && rootId && failure.rootId.toLowerCase() === rootId.toLowerCase() ? failure.message : null,
    navigate,
    navigateTo: (index) => {
      void navigateTo(index);
    },
    navigateBoundary,
  };
}
