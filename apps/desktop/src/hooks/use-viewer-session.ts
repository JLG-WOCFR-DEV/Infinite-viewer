import type { ViewerSessionPage } from '@infinite-viewer/contracts';
import { useCallback, useEffect } from 'react';

import {
  chooseViewerImage,
  consumePendingViewerOpen,
  navigateViewer,
  subscribeViewerSession,
  retireViewerSession,
} from '../services/viewer-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import { useViewerStore } from '../stores/use-viewer-store';

const retiredViewerSessions = new Set<string>();
export async function retireActiveViewerSession(expectedOpenRevision?: number): Promise<void> {
  const previous = useViewerStore.getState().snapshot?.sessionId;
  const retired = await retireViewerSession(expectedOpenRevision);
  if (previous) retiredViewerSessions.add(previous);
  if (retired) retiredViewerSessions.add(retired);
  const library = useLibraryStore.getState();
  if (library.rootId !== null && (library.rootId === previous || library.rootId === retired))
    library.clearLibrary(library.rootId);
  const viewer = useViewerStore.getState();
  if (viewer.snapshot?.sessionId === previous || viewer.snapshot?.sessionId === retired)
    viewer.setSnapshot(null);
}

export interface ViewerSessionListenerAttempt {
  readonly isCurrent: () => boolean;
  readonly subscribe: (onPage: (page: ViewerSessionPage) => void) => Promise<() => void>;
  readonly applyPage: (page: ViewerSessionPage | null) => void;
  readonly onSubscribeError: (error: unknown) => void;
}

export async function attachViewerSessionListener(
  attempt: ViewerSessionListenerAttempt,
): Promise<() => void> {
  let stop: (() => void) | undefined;
  try {
    const unlisten = await attempt.subscribe((page) => {
      if (attempt.isCurrent()) attempt.applyPage(page);
    });
    if (!attempt.isCurrent()) {
      unlisten();
      return () => undefined;
    }
    stop = unlisten;
  } catch (error: unknown) {
    if (attempt.isCurrent()) attempt.onSubscribeError(error);
  }
  return () => {
    stop?.();
    stop = undefined;
  };
}

export function applyViewerSessionPage(page: ViewerSessionPage): void {
  if (retiredViewerSessions.has(page.snapshot.sessionId)) return;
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
    let stop: (() => void) | undefined;
    void consumePendingViewerOpen()
      .then((page) => {
        if (!disposed) applyPage(page);
      })
      .catch((error: unknown) => console.error('Pending viewer open failed', error));
    void attachViewerSessionListener({
      isCurrent: () => !disposed,
      subscribe: subscribeViewerSession,
      applyPage,
      onSubscribeError: (error) => {
        console.error('Viewer session listener failed', error);
      },
    }).then((unlisten) => {
      if (disposed) unlisten();
      else stop = unlisten;
    });
    return () => {
      disposed = true;
      stop?.();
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
