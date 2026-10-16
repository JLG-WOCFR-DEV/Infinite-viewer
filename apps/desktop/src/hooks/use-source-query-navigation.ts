import { useCallback, useEffect, useState } from 'react';
import type { GridDirection } from '@infinite-viewer/contracts';
import type { AssetSelectionMode } from '../stores/library-selection';
import type { SourceQueryWorkspace } from '../source-query-workspace';
import { navigateViewportGrid, revealViewportItem } from '../services/viewport-service';
import { createGridNavigationQueue } from './grid-navigation-queue';

export function useSourceQueryNavigation(workspace: SourceQueryWorkspace, scopeKey: string, wrap: boolean) {
  const [queue] = useState(createGridNavigationQueue);
  useEffect(() => {
    queue.reset(workspace.getSnapshot().selection.selectedLocationKey);
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- Scope changes invalidate queued navigation even when the selected item stays the same.
  }, [queue, scopeKey, workspace]);
  const select = useCallback(
    (id: string | null, mode: AssetSelectionMode = 'replace') => {
      queue.reset(id);
      workspace.select(id, mode);
    },
    [queue, workspace],
  );
  const selectSet = useCallback(
    (ids: ReadonlyArray<string>, mode: 'replace' | 'add' = 'replace') => {
      workspace.selectSet(ids, mode);
      queue.reset(workspace.getSnapshot().selection.selectedLocationKey);
    },
    [queue, workspace],
  );
  const navigateGrid = useCallback(
    (direction: GridDirection, extend: boolean) => {
      if (workspace.getSnapshot().session.loading) return;
      const expected = JSON.stringify(workspace.getSnapshot().context);
      queue.enqueue({
        direction,
        selectedLocationKey: workspace.getSnapshot().selection.selectedLocationKey,
        navigateNative: (payload) =>
          workspace.getSnapshot().sceneReady ? navigateViewportGrid(payload) : Promise.resolve(null),
        onResult: (result) => {
          if (JSON.stringify(workspace.getSnapshot().context) !== expected) return;
          const current = workspace.getSnapshot();
          if (
            result.total !== current.page?.total ||
            (current.orderedItemIds.length > 0 && current.orderedItemIds[result.index] !== result.itemId)
          )
            return;
          void workspace
            .navigateTo(result.index, false, extend ? 'range' : 'replace')
            .then(() => {
              if (JSON.stringify(workspace.getSnapshot().context) === expected)
                return revealViewportItem({ itemId: result.itemId });
              return undefined;
            })
            .catch((cause: unknown) => console.error('Source query reveal failed', cause));
        },
        onFallback: () => {
          if (direction === 'first' || direction === 'last')
            void workspace.navigateTo(
              direction === 'first' ? 0 : (workspace.getSnapshot().page?.total ?? 0) - 1,
              false,
              extend ? 'range' : 'replace',
            );
          else
            workspace.moveSelection(
              direction === 'previous' || direction === 'up' || direction === 'pageUp' ? -1 : 1,
              extend,
            );
        },
        onError: (cause) => console.error('Source query navigation failed', cause),
      });
    },
    [queue, workspace],
  );
  return {
    select,
    selectSet,
    grid: { navigate: navigateGrid },
    focus: {
      error: workspace.getSnapshot().error,
      navigate: (delta: number) => {
        void workspace.navigate(delta, wrap);
      },
      navigateTo: (index: number) => {
        void workspace.navigateTo(index, wrap);
      },
      navigateBoundary: (boundary: 'first' | 'last') => {
        void workspace.navigateTo(boundary === 'first' ? 0 : (workspace.getSnapshot().page?.total ?? 0) - 1);
      },
    },
  };
}
