import type { SearchBrowsePage } from '@infinite-viewer/contracts';
import { Effect, Fiber } from 'effect';
import { useEffect, useState } from 'react';

import { searchLibraryAssets } from '../services/library-service';

export const MIN_LIBRARY_SEARCH_LENGTH = 2;
const SEARCH_DEBOUNCE_MS = 140;

export type LibrarySearchStatus = 'idle' | 'loading' | 'success' | 'error';

export interface LibrarySearchState {
  readonly status: LibrarySearchStatus;
  readonly page: SearchBrowsePage | null;
  readonly error: string | null;
}

const IDLE_SEARCH_STATE: LibrarySearchState = {
  status: 'idle',
  page: null,
  error: null,
};

export function useLibrarySearch(
  enabled: boolean,
  rootId: string | null,
  query: string,
  catalogRevision = 0,
): LibrarySearchState {
  const [state, setState] = useState<LibrarySearchState>(IDLE_SEARCH_STATE);

  useEffect(() => {
    const normalizedQuery = query.trim();
    if (!enabled || !rootId || normalizedQuery.length < MIN_LIBRARY_SEARCH_LENGTH) {
      setState(IDLE_SEARCH_STATE);
      return undefined;
    }

    let interruptSearch = () => undefined;
    const timeoutId = window.setTimeout(() => {
      setState({ status: 'loading', page: null, error: null });
      const fiber = Effect.runFork(
        searchLibraryAssets(rootId, normalizedQuery).pipe(
          Effect.match({
            onFailure: (error) => {
              setState({
                status: 'error',
                page: null,
                error: error instanceof Error ? error.message : String(error),
              });
            },
            onSuccess: (page) => {
              setState({ status: 'success', page, error: null });
            },
          }),
        ),
      );
      interruptSearch = () => {
        Effect.runFork(Fiber.interrupt(fiber));
      };
    }, SEARCH_DEBOUNCE_MS);

    return () => {
      window.clearTimeout(timeoutId);
      interruptSearch();
    };
  }, [catalogRevision, enabled, query, rootId]);

  return state;
}
