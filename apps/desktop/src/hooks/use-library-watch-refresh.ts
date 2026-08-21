import { LIBRARY_EVENTS, type LibraryWatchRescan } from '@infinite-viewer/contracts';
import { useEffect } from 'react';

import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';

export function useLibraryWatchRefresh(): void {
  useEffect(() => {
    if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) return undefined;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void import('@tauri-apps/api/event').then(({ listen }) => {
      if (disposed) return;
      void listen<LibraryWatchRescan>(LIBRARY_EVENTS.watchRescanned, ({ payload }) => {
        if (payload.error !== null) {
          recordDiagnostic('warn', 'library', `Rescan watcher impossible : ${payload.error}`);
          return;
        }
        if (payload.discoveredCount === null) {
          recordDiagnostic('warn', 'library', 'Le rescan watcher ne contient aucun total catalogue.');
          return;
        }
        useLibraryStore.getState().reconcileWatchRescan(payload.rootId, payload.discoveredCount);
      }).then((stopListening) => {
        if (disposed) stopListening();
        else unlisten = stopListening;
      });
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}
