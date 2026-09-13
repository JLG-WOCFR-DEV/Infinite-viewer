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

export const IDLE_SEARCH_STATE: LibrarySearchState = {
  status: 'idle',
  page: null,
  error: null,
};

export function librarySearchRequestKey(
  enabled: boolean,
  rootId: string | null,
  query: string,
  catalogRevision: number,
): string | null {
  const normalizedQuery = query.trim();
  if (!enabled || !rootId || normalizedQuery.length < MIN_LIBRARY_SEARCH_LENGTH) {
    return null;
  }
  return JSON.stringify([rootId, normalizedQuery, catalogRevision]);
}

export function displayedLibrarySearch(
  requestKey: string | null,
  response: { readonly key: string; readonly state: LibrarySearchState } | null,
): LibrarySearchState {
  if (requestKey === null) return IDLE_SEARCH_STATE;
  return response?.state ?? IDLE_SEARCH_STATE;
}

export function useLibrarySearch(
  enabled: boolean,
  rootId: string | null,
  query: string,
  catalogRevision = 0,
): LibrarySearchState {
  const requestKey = librarySearchRequestKey(enabled, rootId, query, catalogRevision);
  const normalizedQuery = query.trim();
  const [response, setResponse] = useState<{
    readonly key: string;
    readonly state: LibrarySearchState;
  } | null>(null);
  if (requestKey === null && response !== null) {
    setResponse(null);
  }

  useEffect(() => {
    if (requestKey === null || rootId === null) return undefined;

    let interruptSearch = () => undefined;
    const timeoutId = window.setTimeout(() => {
      setResponse({
        key: requestKey,
        state: { status: 'loading', page: null, error: null },
      });
      const fiber = Effect.runFork(
        searchLibraryAssets(rootId, normalizedQuery).pipe(
          Effect.match({
            onFailure: (error) => {
              setResponse({
                key: requestKey,
                state: {
                  status: 'error',
                  page: null,
                  error: error instanceof Error ? error.message : String(error),
                },
              });
            },
            onSuccess: (page) => {
              setResponse({ key: requestKey, state: { status: 'success', page, error: null } });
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
  }, [normalizedQuery, requestKey, rootId]);

  return displayedLibrarySearch(requestKey, response);
}
