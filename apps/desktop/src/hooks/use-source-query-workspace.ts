import {
  LIBRARY_EVENTS,
  LibraryWatchRescanSchema,
  type LayoutMode,
  type ChosenSource,
} from '@infinite-viewer/contracts';
import { Effect, Either, Schema } from 'effect';
import { useEffect, useState, useSyncExternalStore } from 'react';
import { SourceQueryWorkspace } from '../source-query-workspace';
import { registerSourceQueryForE2E } from '../source-query-e2e-registry';
import { holdSourceQuerySelectionForE2E } from '../source-query-resume-e2e-barrier';
import { useUiStore } from '../stores/use-ui-store';
import {
  browseSourceQuery,
  reconcileSourceQuerySelection,
  createSourceQuery,
  readSourceQuery,
  runSourceQueryEffect,
  readSourceQueryItems,
  setSourceQueryMembers,
} from '../services/source-query-service';
import { readViewportGridSnapshot, readViewportPageWindow } from '../services/viewport-service';
import {
  BROWSE_WINDOW_PAGE_SIZE,
  BROWSE_WINDOW_MAX_PAGES,
  BROWSE_WINDOW_POLL_MS,
  shouldLoadBrowseWindow,
} from './browse-window-scheduling';

export function useSourceQueryMembers(
  workspace: SourceQueryWorkspace,
  snapshot: ReturnType<SourceQueryWorkspace['getSnapshot']>,
  options: {
    readonly sources: ReadonlyArray<ChosenSource>;
    readonly sourcesLoading: boolean;
    readonly sourceStage: string;
  },
) {
  const active = snapshot.requested;
  const sourceKey = options.sources.map((source) => source.rootId).join(',');
  useEffect(() => {
    if (!active || snapshot.opening || options.sourcesLoading || options.sourceStage !== 'idle') return;
    void workspace.refreshSources(sourceKey ? sourceKey.split(',') : []);
  }, [active, snapshot.opening, options.sourceStage, options.sourcesLoading, sourceKey, workspace]);
}

export function useSourceQueryWorkspace(options: {
  readonly layoutMode: LayoutMode;
  readonly rendererReady: boolean;
}) {
  const [workspace] = useState(
    () =>
      new SourceQueryWorkspace({
        selection: (request) => {
          const reconcile = () => Effect.runPromise(reconcileSourceQuerySelection(request));
          if (import.meta.env.MODE === 'e2e' || import.meta.env.DEV)
            return holdSourceQuerySelectionForE2E(reconcile);
          return reconcile();
        },
        create: (ids) => Effect.runPromise(createSourceQuery(ids)),
        read: (id) => runSourceQueryEffect(readSourceQuery(id)),
        page: (request) => Effect.runPromise(browseSourceQuery(request)),
        members: (id, revision, ids) => Effect.runPromise(setSourceQueryMembers(id, revision, ids)),
        items: async (request) =>
          (await Effect.runPromise(readSourceQueryItems(request))).items.map((item) => item.asset),
      }),
  );
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  useEffect(() => {
    if (import.meta.env.MODE !== 'e2e' && !import.meta.env.DEV) return undefined;
    return registerSourceQueryForE2E(workspace, {
      readLayout: () => useUiStore.getState().layoutMode,
      subscribe: useUiStore.subscribe,
    });
  }, [workspace]);
  const active = snapshot.requested;
  useEffect(() => () => workspace.dispose(), [workspace]);
  useEffect(() => {
    if (!active || !snapshot.context || !options.rendererReady) return undefined;
    let disposed = false,
      busy = false;
    let acceptedOrder = false;
    const poll = async () => {
      if (disposed || busy) return;
      busy = true;
      try {
        const current = workspace.getSnapshot();
        if (current.session.loading || !current.page) return;
        if (!acceptedOrder) {
          const native = await readViewportGridSnapshot();
          if (disposed) return;
          acceptedOrder = workspace.acceptOrder(native);
        }
        if (!acceptedOrder) return;
        if (options.layoutMode === 'focus') {
          const latest = workspace.getSnapshot();
          const itemId = latest.selection.selectedLocationKey;
          if (itemId && !latest.assets.some((asset) => asset.displayItemId === itemId)) {
            const index = latest.orderedItemIds.indexOf(itemId);
            if (index >= 0) await workspace.navigateTo(index, false, 'activate');
          }
          return;
        }
        const target = await readViewportPageWindow(BROWSE_WINDOW_PAGE_SIZE, BROWSE_WINDOW_MAX_PAGES);
        if (disposed) return;
        if (
          shouldLoadBrowseWindow(target, {
            offset: current.page.offset,
            limit: current.page.items.length,
            total: current.page.total,
          })
        )
          await workspace.load(target);
      } catch (cause: unknown) {
        if (!disposed) console.debug('Source query viewport is not ready', cause);
      } finally {
        busy = false;
      }
    };
    void poll();
    const interval = window.setInterval(() => void poll(), BROWSE_WINDOW_POLL_MS);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [active, options.layoutMode, options.rendererReady, snapshot.context, workspace]);
  useEffect(() => {
    if (typeof window === 'undefined' || !window.__TAURI_INTERNALS__) return undefined;
    let disposed = false,
      unlisten: (() => void) | undefined;
    void import('@tauri-apps/api/event').then(async ({ listen }) => {
      if (disposed) return;
      const stop = await listen<unknown>(LIBRARY_EVENTS.watchRescanned, ({ payload }) => {
        const decoded = Schema.decodeUnknownEither(LibraryWatchRescanSchema)(payload);
        const current = workspace.getSnapshot().session;
        if (Either.isRight(decoded) && current.query?.sourceIds.includes(decoded.right.rootId))
          void workspace.refresh();
      });
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [workspace]);
  return { workspace, snapshot, active };
}
