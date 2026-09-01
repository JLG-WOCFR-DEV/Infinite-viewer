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
  const [collections, setCollections] = useState<ReadonlyArray<ManualCollectionSummary>>([]);
  const [activeCollectionId, setActiveCollectionId] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [busyCollectionId, setBusyCollectionId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshRevision, setRefreshRevision] = useState(0);
  const requestRevision = useRef(0);

  useEffect(() => {
    setActiveCollectionId(null);
    setCollections([]);
    setError(null);
  }, [rootId]);

  useEffect(() => {
    if (!rootId || libraryStatus !== 'ready') {
      setLoading(false);
      return undefined;
    }
    const revision = requestRevision.current + 1;
    requestRevision.current = revision;
    let active = true;
    setLoading(true);
    setError(null);
    void listManualCollections(rootId).then(
      (nextCollections) => {
        if (!active || requestRevision.current !== revision) return;
        setCollections(nextCollections);
        setActiveCollectionId((current) =>
          current && nextCollections.some((collection) => collection.collectionId === current)
            ? current
            : null,
        );
        setLoading(false);
      },
      (cause: unknown) => {
        if (!active || requestRevision.current !== revision) return;
        const message = errorMessage(cause);
        setError(message);
        setLoading(false);
        recordDiagnostic('warn', 'library', message);
      },
    );
    return () => {
      active = false;
      requestRevision.current += 1;
    };
  }, [catalogRevision, libraryStatus, refreshRevision, rootId]);

  const refresh = useCallback(() => setRefreshRevision((current) => current + 1), []);
  const select = useCallback(
    (collectionId: string | null) => {
      if (isBlocked() || busyCollectionId !== null) return;
      setError(null);
      setActiveCollectionId(collectionId);
    },
    [busyCollectionId, isBlocked],
  );

  const mutateSelection = useCallback(
    async (collectionId: string, add: boolean): Promise<boolean> => {
      if (!rootId || selectedLocationKeys.length === 0 || isBlocked() || busyCollectionId !== null) {
        return false;
      }
      setBusyCollectionId(collectionId);
      setError(null);
      try {
        const mutation = add
          ? await addLocationsToManualCollection(rootId, collectionId, selectedLocationKeys)
          : await removeLocationsFromManualCollection(rootId, collectionId, selectedLocationKeys);
        if (mutation.changedCount > 0 && activeCollectionId === collectionId) invalidateBrowse();
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setError(message);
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
      setError(null);
      try {
        const collection = await createManualCollection(name);
        if (selectedLocationKeys.length > 0) {
          await addLocationsToManualCollection(rootId, collection.collectionId, selectedLocationKeys);
        }
        setActiveCollectionId(collection.collectionId);
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setError(message);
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
      setError(null);
      try {
        const deleted = await deleteManualCollection(collectionId);
        if (!deleted) throw new Error('Cette collection n’existe plus.');
        if (activeCollectionId === collectionId) {
          setActiveCollectionId(null);
          invalidateBrowse();
        }
        refresh();
        return true;
      } catch (cause: unknown) {
        const message = errorMessage(cause);
        setError(message);
        recordDiagnostic('warn', 'library', message);
        return false;
      } finally {
        setBusyCollectionId(null);
      }
    },
    [activeCollectionId, busyCollectionId, invalidateBrowse, isBlocked, refresh],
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
