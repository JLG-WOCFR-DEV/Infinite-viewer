import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { useEffect } from 'react';

import { useLibraryStore } from '../stores/use-library-store';

export interface LastLibraryRestoreAttempt {
  readonly isCurrent: () => boolean;
  readonly load: () => Promise<ReopenedLibrary | null>;
  readonly complete: (library: ReopenedLibrary) => void;
  readonly fail: (message: string) => void;
}

/** Idle home never reopens a previous root. Recents stay clickable; `load` exists so tests can prove it is not called. */
export async function restoreLastLibrary(attempt: LastLibraryRestoreAttempt): Promise<void> {
  if (!attempt.isCurrent()) return;
}

export function useLastLibraryRestore(): void {
  useEffect(() => {
    let active = true;
    void restoreLastLibrary({
      isCurrent: () => {
        const library = useLibraryStore.getState();
        return active && library.status === 'idle' && library.rootId === null;
      },
      load: async () => null,
      complete: () => undefined,
      fail: () => undefined,
    });
    return () => {
      active = false;
    };
  }, []);
}
