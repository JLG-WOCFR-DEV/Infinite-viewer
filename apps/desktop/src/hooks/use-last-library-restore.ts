import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { useEffect } from 'react';

import { useLibraryStore } from '../stores/use-library-store';

export interface LastLibraryRestoreAttempt {
  readonly isCurrent: () => boolean;
  readonly load: () => Promise<ReopenedLibrary | null>;
  readonly complete: (library: ReopenedLibrary) => void;
  readonly fail: (message: string) => void;
}

export async function restoreLastLibrary(attempt: LastLibraryRestoreAttempt): Promise<void> {
  if (!attempt.isCurrent()) return;
  try {
    const library = await attempt.load();
    if (!library || !attempt.isCurrent()) return;
    attempt.complete(library);
  } catch (error: unknown) {
    if (attempt.isCurrent()) attempt.fail(error instanceof Error ? error.message : String(error));
  }
}

export function useLastLibraryRestore(load: LastLibraryRestoreAttempt['load']): void {
  const setLibrary = useLibraryStore((state) => state.setLibrary);
  const setLibraryError = useLibraryStore((state) => state.setError);

  useEffect(() => {
    let active = true;
    const isCurrent = () => {
      const library = useLibraryStore.getState();
      return active && library.status === 'idle' && library.rootId === null;
    };
    void restoreLastLibrary({
      isCurrent,
      load,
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
    return () => {
      active = false;
    };
  }, [load, setLibrary, setLibraryError]);
}
