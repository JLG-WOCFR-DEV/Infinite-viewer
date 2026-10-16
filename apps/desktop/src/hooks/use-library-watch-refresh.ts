import { LIBRARY_EVENTS, LibraryWatchRescanSchema } from '@infinite-viewer/contracts';
import { Either, Schema } from 'effect';
import { useEffect } from 'react';

import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';
import { RECENT_LIBRARIES_REFRESH_EVENT } from './use-library-switcher';

export function applyLibraryWatchRescan(value: unknown): void {
  const decoded = Schema.decodeUnknownEither(LibraryWatchRescanSchema)(value);
  if (Either.isLeft(decoded)) {
    recordDiagnostic('warn', 'library', 'Le résultat de la surveillance du dossier est incompatible.');
    return;
  }
  const payload = decoded.right;
  // Availability can change even when enumeration failed; never reconcile that incomplete scan.
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
  if (payload.error !== null) {
    recordDiagnostic('warn', 'library', `Rescan watcher impossible : ${payload.error}`);
    return;
  }
  if (payload.catalogTotal === null) {
    recordDiagnostic('warn', 'library', 'Le rescan watcher ne contient aucun total catalogue.');
    return;
  }
  useLibraryStore.getState().reconcileWatchRescan(payload.rootId, payload.catalogTotal);
}

export function useLibraryWatchRefresh(): void {
  useEffect(() => {
    if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) return undefined;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void import('@tauri-apps/api/event').then(({ listen }) => {
      if (disposed) return;
      void listen<unknown>(LIBRARY_EVENTS.watchRescanned, ({ payload }) => {
        applyLibraryWatchRescan(payload);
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
