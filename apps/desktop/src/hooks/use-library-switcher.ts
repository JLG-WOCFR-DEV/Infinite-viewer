import type { RecentLibrarySummary, ReopenedLibrary } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef, useState } from 'react';

import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';

export const RECENT_LIBRARIES_REFRESH_EVENT = 'infinite-viewer:recent-libraries-refresh';

export function shouldListRecentLibraries(status: LibraryStatus): boolean {
  return status === 'idle' || status === 'ready' || status === 'error';
}

export interface SwitchRecentLibraryAttempt {
  readonly currentRootId: string | null;
  readonly requestedRootId: string;
  readonly isBlocked: () => boolean;
  readonly isCurrent: () => boolean;
  readonly load: (rootId: string) => Promise<ReopenedLibrary | null>;
  readonly prepare: () => void;
  readonly setStatus: (status: LibraryStatus) => void;
  readonly complete: (library: ReopenedLibrary) => void;
  readonly fail: (message: string) => void;
}

export async function switchRecentLibrary(attempt: SwitchRecentLibraryAttempt): Promise<boolean> {
  if (attempt.isBlocked() || attempt.currentRootId?.toLowerCase() === attempt.requestedRootId.toLowerCase()) {
    return false;
  }
  attempt.prepare();
  attempt.setStatus('selecting');
  try {
    const library = await attempt.load(attempt.requestedRootId);
    if (!attempt.isCurrent()) return false;
    if (!library) throw new Error('Cette bibliothèque locale n’est plus disponible.');
    attempt.complete(library);
    return true;
  } catch (error: unknown) {
    if (attempt.isCurrent()) attempt.fail(error instanceof Error ? error.message : String(error));
    return false;
  }
}

interface UseLibrarySwitcherOptions {
  readonly rootId: string | null;
  readonly status: LibraryStatus;
  readonly isBlocked: () => boolean;
  readonly list: () => Promise<ReadonlyArray<RecentLibrarySummary>>;
  readonly open: (rootId: string) => Promise<ReopenedLibrary | null>;
  readonly beforeSwitch: () => void;
}

interface LibrarySwitcher {
  readonly libraries: ReadonlyArray<RecentLibrarySummary>;
  readonly loading: boolean;
  readonly error: string | null;
  readonly switchingRootId: string | null;
  readonly switchTo: (rootId: string) => Promise<void>;
}

export function useLibrarySwitcher({
  rootId,
  status,
  isBlocked,
  list,
  open,
  beforeSwitch,
}: UseLibrarySwitcherOptions): LibrarySwitcher {
  const setLibrary = useLibraryStore((state) => state.setLibrary);
  const setLibraryStatus = useLibraryStore((state) => state.setStatus);
  const setLibraryError = useLibraryStore((state) => state.setError);
  const [libraries, setLibraries] = useState<ReadonlyArray<RecentLibrarySummary>>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [switchingRootId, setSwitchingRootId] = useState<string | null>(null);
  const requestRevision = useRef(0);
  const switchingRootIdRef = useRef<string | null>(null);

  useEffect(
    () => () => {
      requestRevision.current += 1;
    },
    [],
  );

  useEffect(() => {
    if (!shouldListRecentLibraries(status)) return undefined;
    let active = true;
    const loadList = () => {
      setLoading(true);
      setError(null);
      void list().then(
        (nextLibraries) => {
          if (!active) return;
          setLibraries(nextLibraries);
          setLoading(false);
        },
        (cause: unknown) => {
          if (!active) return;
          const message = cause instanceof Error ? cause.message : String(cause);
          setError(message);
          setLoading(false);
          recordDiagnostic('warn', 'library', message);
        },
      );
    };
    loadList();
    window.addEventListener(RECENT_LIBRARIES_REFRESH_EVENT, loadList);
    return () => {
      active = false;
      window.removeEventListener(RECENT_LIBRARIES_REFRESH_EVENT, loadList);
    };
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- rootId reloads recents after a library switch; the list call does not read it.
  }, [list, rootId, status]);

  const switchTo = useCallback(
    async (requestedRootId: string) => {
      if (
        switchingRootIdRef.current !== null ||
        isBlocked() ||
        rootId?.toLowerCase() === requestedRootId.toLowerCase()
      ) {
        return;
      }
      const revision = requestRevision.current + 1;
      // The aggregate view has no displayed root; the backing store can retain the previous one.
      const retainedRootId = useLibraryStore.getState().rootId;
      requestRevision.current = revision;
      switchingRootIdRef.current = requestedRootId;
      setSwitchingRootId(requestedRootId);
      await switchRecentLibrary({
        currentRootId: rootId,
        requestedRootId,
        isBlocked,
        isCurrent: () =>
          requestRevision.current === revision && useLibraryStore.getState().rootId === retainedRootId,
        load: open,
        prepare: beforeSwitch,
        setStatus: setLibraryStatus,
        complete: (library) =>
          setLibrary({
            rootId: library.rootId,
            rootPath: library.rootPath,
            total: library.total,
            offset: library.offset,
            assets: library.assets,
            issues: [],
          }),
        fail: setLibraryError,
      });
      if (requestRevision.current === revision) {
        switchingRootIdRef.current = null;
        setSwitchingRootId(null);
      }
    },
    [beforeSwitch, isBlocked, open, rootId, setLibrary, setLibraryError, setLibraryStatus],
  );

  return { libraries, loading, error, switchingRootId, switchTo };
}
