import type {
  BrowseAsset,
  BrowseClassificationFilter,
  BrowseSort,
  SearchBrowsePage,
} from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT, EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { Effect, Fiber } from 'effect';
import { useEffect, useRef, useState } from 'react';

import { acceptedPreviewRelativePath } from '../photo-filmstrip-model';
import { searchSourceQuery } from '../services/source-query-service';
import { browseItemId, sourceQueryDisplayAssets, type BrowseDisplayAsset } from '../browse-display-asset';
import { searchLibraryAssets, type LibrarySearchScopeFields } from '../services/library-service';
import { subscribePreviewCache } from '../services/media-worker-service';

export const MIN_LIBRARY_SEARCH_LENGTH = 2;
const SEARCH_DEBOUNCE_MS = 140;
export const LIBRARY_SEARCH_LIMIT = 40;

export type LibrarySearchScopeKind = 'active' | 'library';

export interface LibrarySearchScope {
  readonly kind: LibrarySearchScopeKind;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly folderPrefix: string | null;
  readonly sort: BrowseSort;
}

export const DEFAULT_LIBRARY_SEARCH_SCOPE: LibrarySearchScope = {
  kind: 'active',
  filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
  collectionId: null,
  folderPrefix: null,
  sort: DEFAULT_BROWSE_SORT,
};

export type LibrarySearchStatus = 'idle' | 'loading' | 'success' | 'error';

export interface SourceSearchContext {
  readonly queryId: string;
  readonly revision: number;
}
export interface SourceSearchBrowsePage {
  readonly queryId: string;
  readonly revision: number;
  readonly query: string;
  readonly offset: number;
  readonly total: number;
  readonly contextTotal: number;
  readonly catalogTotal: number;
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
}

export type LibrarySearchPage = SearchBrowsePage | SourceSearchBrowsePage;

export interface LibrarySearchState {
  readonly status: LibrarySearchStatus;
  readonly page: LibrarySearchPage | null;
  readonly error: string | null;
  readonly responseKey: string | null;
}

export const IDLE_SEARCH_STATE: LibrarySearchState = {
  status: 'idle',
  page: null,
  error: null,
  responseKey: null,
};

/** Parameters actually sent. A whole-library search keeps the current sort and drops the view. */
export function effectiveLibrarySearchScope(scope: LibrarySearchScope): LibrarySearchScope {
  if (scope.kind === 'library') {
    return {
      kind: 'library',
      filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
      collectionId: null,
      folderPrefix: null,
      sort: scope.sort,
    };
  }
  return scope;
}

export function librarySearchScopeFields(scope: LibrarySearchScope): LibrarySearchScopeFields {
  const effective = effectiveLibrarySearchScope(scope);
  return {
    filter: effective.filter,
    sort: effective.sort,
    collectionId: effective.collectionId,
    folderPrefix: effective.folderPrefix,
  };
}

export function librarySearchRequestKey(
  enabled: boolean,
  rootId: string | null,
  query: string,
  catalogRevision: number,
  scope: LibrarySearchScope = DEFAULT_LIBRARY_SEARCH_SCOPE,
  sourceContext: SourceSearchContext | null = null,
): string | null {
  const normalizedQuery = query.trim();
  if (!enabled || (!rootId && !sourceContext) || normalizedQuery.length < MIN_LIBRARY_SEARCH_LENGTH) {
    return null;
  }
  const effective = effectiveLibrarySearchScope(scope);
  return JSON.stringify([
    sourceContext ? { kind: 'sources', queryId: sourceContext.queryId } : rootId,
    normalizedQuery,
    sourceContext?.revision ?? catalogRevision,
    effective.kind,
    effective.filter,
    effective.collectionId,
    effective.folderPrefix,
    effective.sort,
  ]);
}

export function displayedLibrarySearch(
  requestKey: string | null,
  response: { readonly key: string; readonly state: LibrarySearchState } | null,
): LibrarySearchState {
  if (requestKey === null) return IDLE_SEARCH_STATE;
  return response?.state ?? IDLE_SEARCH_STATE;
}

export function patchSearchPreview(
  current: { readonly key: string; readonly state: LibrarySearchState } | null,
  notification: {
    readonly assetId: string;
    readonly locationKey: string;
    readonly geometryRevision: number;
    readonly cachePath: string;
  },
): { readonly key: string; readonly state: LibrarySearchState } | null {
  const page = current?.state.page;
  const cachePath = acceptedPreviewRelativePath(notification.cachePath);
  if (!current || !page || !cachePath) return current;
  let changed = false;
  const assets = page.assets.map((asset) => {
    if (
      asset.assetId !== notification.assetId ||
      asset.locationKey !== notification.locationKey ||
      asset.geometryRevision !== notification.geometryRevision ||
      asset.previewCachePath === cachePath
    ) {
      return asset;
    }
    changed = true;
    return { ...asset, previewCachePath: cachePath };
  });
  if (!changed) return current;
  return { ...current, state: { ...current.state, page: { ...page, assets } } };
}

export function searchResultIsCurrent(
  requestKey: string | null,
  state: LibrarySearchState,
  asset: BrowseAsset,
): boolean {
  if (requestKey === null || state.responseKey !== requestKey || state.status !== 'success' || !state.page) {
    return false;
  }
  if (asset.layoutIndex >= state.page.contextTotal) return false;
  return state.page.assets.some(
    (item) =>
      browseItemId(item) === browseItemId(asset) &&
      item.rootId === asset.rootId &&
      item.layoutIndex === asset.layoutIndex,
  );
}

export function useLibrarySearch(
  enabled: boolean,
  rootId: string | null,
  query: string,
  catalogRevision = 0,
  scope: LibrarySearchScope = DEFAULT_LIBRARY_SEARCH_SCOPE,
  sourceContext: SourceSearchContext | null = null,
): LibrarySearchState {
  const requestKey = librarySearchRequestKey(enabled, rootId, query, catalogRevision, scope, sourceContext);
  const normalizedQuery = query.trim();
  const sourceQueryId = sourceContext?.queryId ?? null;
  const sourceRevision = sourceContext?.revision ?? 0;
  const scopeFieldsRef = useRef(librarySearchScopeFields(scope));
  const [response, setResponse] = useState<{
    readonly key: string;
    readonly state: LibrarySearchState;
  } | null>(null);
  if (requestKey === null && response !== null) {
    setResponse(null);
  }

  useEffect(() => {
    scopeFieldsRef.current = librarySearchScopeFields(scope);
  }, [scope]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void subscribePreviewCache((notification) => {
      if (disposed) return;
      setResponse((current) => patchSearchPreview(current, notification));
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error: unknown) => console.error('Search preview listener failed', error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (requestKey === null || (rootId === null && sourceQueryId === null)) return undefined;

    let interruptSearch = () => undefined;
    const timeoutId = window.setTimeout(() => {
      setResponse({
        key: requestKey,
        state: { status: 'loading', page: null, error: null, responseKey: requestKey },
      });
      const fields = scopeFieldsRef.current;
      const load = sourceQueryId
        ? searchSourceQuery({
            queryId: sourceQueryId,
            expectedRevision: sourceRevision,
            query: normalizedQuery,
            filter: fields.filter ?? EMPTY_BROWSE_CLASSIFICATION_FILTER,
            sort: fields.sort ?? DEFAULT_BROWSE_SORT,
            offset: 0,
            limit: LIBRARY_SEARCH_LIMIT,
          }).pipe(
            Effect.map((page): LibrarySearchPage => ({
              ...page,
              assets: sourceQueryDisplayAssets(page.items),
            })),
          )
        : searchLibraryAssets(rootId!, normalizedQuery, 0, LIBRARY_SEARCH_LIMIT, fields).pipe(
            Effect.map((page): LibrarySearchPage => page),
          );
      const fiber = Effect.runFork(
        load.pipe(
          Effect.match({
            onFailure: (error) => {
              setResponse({
                key: requestKey,
                state: {
                  status: 'error',
                  page: null,
                  error: error instanceof Error ? error.message : String(error),
                  responseKey: requestKey,
                },
              });
            },
            onSuccess: (page) => {
              setResponse({
                key: requestKey,
                state: { status: 'success', page, error: null, responseKey: requestKey },
              });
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
  }, [normalizedQuery, requestKey, rootId, sourceQueryId, sourceRevision]);

  return displayedLibrarySearch(requestKey, response);
}
