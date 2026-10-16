import type { LayoutMode } from '@infinite-viewer/contracts';
import { useEffect } from 'react';

import { readBrowsePage } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import { restoredBrowseSelection } from '../temporary-library-photo';

/** Restores the grid captured before a whole-library Photo session when Photo closes. */
export function useTemporaryLibraryPhotoRestore(layoutMode: LayoutMode): void {
  // Grid and Canvas share the restoration. Switching between them must not cancel
  // the pending page read; reopening Photo still cancels it through the cleanup.
  const photoOpen = layoutMode === 'focus';

  useEffect(() => {
    if (photoOpen) return undefined;

    const session = useLibraryStore.getState().temporaryLibraryPhoto;
    const rootId = useLibraryStore.getState().rootId;
    if (!session || !rootId) return undefined;
    if (useLibraryStore.getState().catalogRevision === session.catalogRevision) {
      useLibraryStore.getState().finishTemporaryLibraryPhoto(null);
      return undefined;
    }

    let cancelled = false;
    void readBrowsePage(
      rootId,
      session.windowOffset,
      Math.max(session.windowLimit, 1),
      session.filter,
      session.collectionId,
      session.sort,
      session.folderPrefix,
    )
      .then((page) => {
        if (cancelled || useUiStore.getState().layoutMode === 'focus') return;
        const live = useLibraryStore.getState();
        if (live.temporaryLibraryPhoto !== session) return;
        live.finishTemporaryLibraryPhoto(restoredBrowseSelection(session, page));
      })
      .catch((error: unknown) => {
        console.error('Temporary Photo restore failed', error);
        if (cancelled || useUiStore.getState().layoutMode === 'focus') return;
        const live = useLibraryStore.getState();
        if (live.temporaryLibraryPhoto !== session) return;
        live.finishTemporaryLibraryPhoto(null);
      });

    return () => {
      cancelled = true;
    };
  }, [photoOpen]);
}
