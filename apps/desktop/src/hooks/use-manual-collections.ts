import type { ManualCollectionSummary } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import {
  addLocationsToManualCollection,
  createManualCollection,
  deleteManualCollection,
  listManualCollections,
  removeLocationsFromManualCollection,
} from '../services/library-service';
import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';

interface UseManualCollectionsOptions {
  readonly rootId: string | null;
  readonly libraryStatus: LibraryStatus;
  readonly catalogRevision: number;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly isBlocked: () => boolean;
}

export interface ManualCollectionsState {
  readonly collections: ReadonlyArray<ManualCollectionSummary>;
  readonly activeCollectionId: string | null;
  readonly activeCollection: ManualCollectionSummary | null;
  readonly loading: boolean;
  readonly busyCollectionId: string | null;
  readonly error: string | null;
  readonly select: (collectionId: string | null) => void;
  readonly create: (name: string) => Promise<boolean>;
  readonly addSelection: (collectionId: string) => Promise<boolean>;
  readonly removeSelection: (collectionId: string) => Promise<boolean>;
  readonly deleteCollection: (collectionId: string) => Promise<boolean>;
}

const EMPTY_COLLECTIONS: ReadonlyArray<ManualCollectionSummary> = [];

function errorMessage(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export function useManualCollections({
  rootId,
  libraryStatus,
  catalogRevision,
  selectedLocationKeys,
  isBlocked,
}: UseManualCollectionsOptions): ManualCollectionsState {
  const invalidateBrowse = useLibraryStore((state) => state.invalidateBrowse);
  const [refreshRevision, setRefreshRevision] = useState(0);
  const [busyCollectionId, setBusyCollectionId] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<{
    readonly rootId: string;
    readonly loadKey: string;
    readonly collections: ReadonlyArray<ManualCollectionSummary>;
  } | null>(null);
  const [errorState, setErrorState] = useState<{
    readonly key: string | null;
    readonly value: string | null;
  }>({ key: rootId, value: null });
  const [selection, setSelection] = useState<{
    readonly rootId: string | null;
    readonly collectionId: string | null;
  }>({ rootId, collectionId: null });
  const requestRevision = useRef(0);
  if (loaded !== null && loaded.rootId !== rootId) {
    setLoaded(null);
  }
  if (selection.rootId !== rootId) {
    setSelection({ rootId, collectionId: null });
  }

  const collections = loaded?.rootId === rootId ? loaded.collections : EMPTY_COLLECTIONS;
  const error = errorState.key === rootId ? errorState.value : null;
  const activeCollectionId = selection.rootId === rootId ? selection.collectionId : null;
  const loadKey =
    rootId && libraryStatus === 'ready' ? `${rootId}:${catalogRevision}:${refreshRevision}` : null;
  const loading = loadKey !== null && loaded?.loadKey !== loadKey;

  useEffect(() => {
    if (loadKey === null || rootId === null) return undefined;
    const revision = requestRevision.current + 1;
    requestRevision.current = revision;
    let active = true;
    void listManualCollections(rootId).then(
      (nextCollections) => {
        if (!active || requestRevision.current !== revision) return;
        setLoaded({ rootId, loadKey, collections: nextCollections });
        setErrorState({ key: rootId, value: null });
        setSelection((current) => {
          const currentId = current.rootId === rootId ? current.collectionId : null;
          return {
            rootId,
            collectionId:
              currentId && nextCollections.some((collection) => collection.collectionId === currentId)
                ? currentId
                : null,
          };
        });
      },
      (cause: unknown) => {
        if (!active || requestRevision.current !== revision) return;
        const message = errorMessage(cause);
        setLoaded((current) => ({
          rootId,
          loadKey,
          collections: current?.rootId === rootId ? current.collections : [],
        }));
        setErrorState({ key: rootId, value: message });
        recordDiagnostic('warn', 'library', message);
      },
    );
    return () => {
      active = false;
      requestRevision.current += 1;
    };
  }, [loadKey, rootId]);

  const refresh = useCallback(() => setRefreshRevision((current) => current + 1), []);
  const select = useCallback(
    (collectionId: string | null) => {
      if (isBlocked() || busyCollectionId !== null) return;
      setErrorState({ key: rootId, value: null });
      setSelection({ rootId, collectionId });
    },
    [busyCollectionId, isBlocked, rootId],
  );

  const mutateSelection = useCallback(
    async (collectionId: string, add: boolean): Promise<boolean> => {
      if (!rootId || selectedLocationKeys.length === 0 || isBlocked() || busyCollectionId !== null) {
        return false;
      }
      setBusyCollectionId(collectionId);
      setErrorState({ key: rootId, value: null });
      try {
        const mutation = add
          ? await addLocationsToManualCollection(rootId, collectionId, selectedLocationKeys)
          : await removeLocationsFromManualCollection(rootId, collectionId, selectedLocationKeys);
        if (mutation.changedCount > 0 && activeCollectionId === collectionId) invalidateBrowse();
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setErrorState({ key: rootId, value: message });
        recordDiagnostic('warn', 'library', message);
        return false;
      } finally {
        setBusyCollectionId(null);
      }
    },
    [
      activeCollectionId,
      busyCollectionId,
      invalidateBrowse,
      isBlocked,
      refresh,
      rootId,
      selectedLocationKeys,
    ],
  );

  const create = useCallback(
    async (name: string): Promise<boolean> => {
      if (!rootId || isBlocked() || busyCollectionId !== null) return false;
      setBusyCollectionId('new');
      setErrorState({ key: rootId, value: null });
      try {
        const collection = await createManualCollection(name);
        if (selectedLocationKeys.length > 0) {
          await addLocationsToManualCollection(rootId, collection.collectionId, selectedLocationKeys);
        }
        setSelection({ rootId, collectionId: collection.collectionId });
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setErrorState({ key: rootId, value: message });
        recordDiagnostic('warn', 'library', message);
        return false;
      } finally {
        setBusyCollectionId(null);
      }
    },
    [busyCollectionId, isBlocked, refresh, rootId, selectedLocationKeys],
  );

  const deleteCollection = useCallback(
    async (collectionId: string): Promise<boolean> => {
      if (isBlocked() || busyCollectionId !== null) return false;
      setBusyCollectionId(collectionId);
      setErrorState({ key: rootId, value: null });
      try {
        const deleted = await deleteManualCollection(collectionId);
        if (!deleted) throw new Error('Cette collection n’existe plus.');
        if (activeCollectionId === collectionId) {
          setSelection({ rootId, collectionId: null });
          invalidateBrowse();
        }
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setErrorState({ key: rootId, value: message });
        recordDiagnostic('warn', 'library', message);
        return false;
      } finally {
        setBusyCollectionId(null);
      }
    },
    [activeCollectionId, busyCollectionId, invalidateBrowse, isBlocked, refresh, rootId],
  );

  const activeCollection = useMemo(
    () =>
      activeCollectionId
        ? (collections.find((collection) => collection.collectionId === activeCollectionId) ?? null)
        : null,
    [activeCollectionId, collections],
  );

  return {
    collections,
    activeCollectionId,
    activeCollection,
    loading,
    busyCollectionId,
    error,
    select,
    create,
    addSelection: (collectionId) => mutateSelection(collectionId, true),
    removeSelection: (collectionId) => mutateSelection(collectionId, false),
    deleteCollection,
  };
}
