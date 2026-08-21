import {
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  type BrowseClassificationFilter,
  type BrowsePage,
} from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';

import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';

export interface BrowseFilterLoadAttempt {
  readonly rootId: string | null;
  readonly libraryReady: boolean;
  readonly catalogRevision: number;
  readonly filter: BrowseClassificationFilter;
  readonly readPage: (rootId: string, filter: BrowseClassificationFilter) => Promise<BrowsePage>;
  readonly onIdle: () => void;
  readonly onLoading: () => void;
  readonly onPage: (page: BrowsePage, expectedCatalogRevision: number) => void;
  readonly onError: (message: string) => void;
  readonly onSettled: () => void;
}

export class BrowseFilterLoadController {
  private generation = 0;

  invalidate(): void {
    this.generation += 1;
  }

  async load(attempt: BrowseFilterLoadAttempt): Promise<void> {
    const generation = this.generation + 1;
    this.generation = generation;
    if (!attempt.rootId || !attempt.libraryReady) {
      attempt.onIdle();
      return;
    }

    attempt.onLoading();
    try {
      const page = await attempt.readPage(attempt.rootId, attempt.filter);
      if (this.generation !== generation) return;
      attempt.onPage(page, attempt.catalogRevision);
    } catch (error: unknown) {
      if (this.generation !== generation) return;
      attempt.onError(error instanceof Error ? error.message : String(error));
    } finally {
      if (this.generation === generation) attempt.onSettled();
    }
  }
}

export interface UseBrowseClassificationFilterOptions {
  readonly rootId: string | null;
  readonly libraryStatus: LibraryStatus;
  readonly catalogRevision: number;
  readonly readPage: BrowseFilterLoadAttempt['readPage'];
}

export interface BrowseClassificationFilterState {
  readonly filter: BrowseClassificationFilter;
  readonly setFilter: Dispatch<SetStateAction<BrowseClassificationFilter>>;
  readonly loading: boolean;
  readonly error: string | null;
  readonly reset: () => void;
}

export function useBrowseClassificationFilter({
  rootId,
  libraryStatus,
  catalogRevision,
  readPage,
}: UseBrowseClassificationFilterOptions): BrowseClassificationFilterState {
  const setBrowseView = useLibraryStore((state) => state.setBrowseView);
  const [filter, setFilter] = useState<BrowseClassificationFilter>(EMPTY_BROWSE_CLASSIFICATION_FILTER);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const controllerRef = useRef<BrowseFilterLoadController | null>(null);
  if (controllerRef.current === null) controllerRef.current = new BrowseFilterLoadController();
  const controller = controllerRef.current;

  useEffect(() => {
    void controller.load({
      rootId,
      libraryReady: libraryStatus === 'ready',
      catalogRevision,
      filter,
      readPage,
      onIdle: () => {
        setLoading(false);
        setError(null);
      },
      onLoading: () => {
        setLoading(true);
        setError(null);
      },
      onPage: setBrowseView,
      onError: setError,
      onSettled: () => setLoading(false),
    });
    return () => controller.invalidate();
  }, [catalogRevision, controller, filter, libraryStatus, readPage, rootId, setBrowseView]);

  const reset = useCallback(() => {
    setFilter(EMPTY_BROWSE_CLASSIFICATION_FILTER);
    setError(null);
  }, []);

  return { filter, setFilter, loading, error, reset };
}
