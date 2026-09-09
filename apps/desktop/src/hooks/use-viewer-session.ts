import type { ViewerSessionPage } from '@infinite-viewer/contracts';
import { VIEWER_EVENTS } from '@infinite-viewer/contracts';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useEffect } from 'react';

import { chooseViewerImage, consumePendingViewerOpen, navigateViewer } from '../services/viewer-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import { useViewerStore } from '../stores/use-viewer-store';

export function applyViewerSessionPage(page: ViewerSessionPage): void {
  const requested = page.snapshot.requestedItemId;
  const total = page.snapshot.total;
  const previousAssets = useLibraryStore.getState().assets;
  useViewerStore.getState().setSnapshot(page.snapshot);
  useLibraryStore.getState().setLibrary({
    rootId: page.snapshot.sessionId,
    rootPath: 'Dossier ouvert',
    total: total ?? page.items.length,
    offset: page.items[0]?.layoutIndex ?? 0,
    assets: page.items.map((item) => {
      const previous = previousAssets.find((asset) => asset.locationKey === item.locationKey);
      return {
        ...item,
        width: item.width ?? previous?.width ?? null,
        height: item.height ?? previous?.height ?? null,
      };
    }),
    issues: [],
    scanSummary: null,
  });
  if (requested) {
    useLibraryStore.getState().selectLocation(requested);
  }
  useUiStore.getState().enterFocus();
}

export function useViewerSession(): {
  readonly openImage: () => Promise<void>;
  readonly navigate: (command: 'previous' | 'next' | 'first' | 'last') => Promise<void>;
} {
  const applyPage = useCallback((page: ViewerSessionPage | null) => {
    if (page) applyViewerSessionPage(page);
  }, []);

  useEffect(() => {
    let disposed = false;
    void consumePendingViewerOpen()
      .then((page) => {
        if (!disposed) applyPage(page);
      })
      .catch((error: unknown) => console.error('Pending viewer open failed', error));
    const unlisten = listen<ViewerSessionPage>(VIEWER_EVENTS.snapshot, (event) => {
      applyPage(event.payload);
    });
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
    };
  }, [applyPage]);

  return {
    openImage: useCallback(async () => {
      applyPage(await chooseViewerImage());
    }, [applyPage]),
    navigate: useCallback(
      async (command) => {
        const revision = useViewerStore.getState().snapshot?.contentRevision ?? 0;
        applyPage(await navigateViewer(command, revision));
      },
      [applyPage],
    ),
  };
}
