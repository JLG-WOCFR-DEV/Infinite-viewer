import type { LayoutMode } from '@infinite-viewer/contracts';
import { useEffect, useRef } from 'react';
import type { SourceQueryWorkspace, SourceQueryWorkspaceSnapshot } from '../source-query-workspace';
import { useUiStore } from '../stores/use-ui-store';

/** Return from a whole-source Photo search using native metadata; camera ownership stays native. */
export function useSourceSearchViewRestore(
  workspace: SourceQueryWorkspace,
  snapshot: SourceQueryWorkspaceSnapshot,
  layoutMode: LayoutMode,
): void {
  const wasPhoto = useRef(false);
  const photoOpen = layoutMode === 'focus';
  const revision = snapshot.context?.revision;
  useEffect(() => {
    if (!snapshot.requested) {
      wasPhoto.current = false;
      return undefined;
    }
    if (photoOpen) {
      wasPhoto.current = true;
      return undefined;
    }
    if (!snapshot.returnView) {
      wasPhoto.current = false;
      return undefined;
    }
    if (!wasPhoto.current || snapshot.error || revision === undefined) return undefined;
    let cancelled = false;
    void workspace
      .restoreSearchView(() => !cancelled && useUiStore.getState().layoutMode !== 'focus')
      .then((restored) => {
        if (restored) wasPhoto.current = false;
      })
      .catch((cause: unknown) => console.debug('Source search return unavailable', cause));
    return () => {
      cancelled = true;
    };
  }, [workspace, photoOpen, snapshot.requested, snapshot.returnView, snapshot.error, revision]);
}
