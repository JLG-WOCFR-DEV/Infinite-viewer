import type { useApplicationStoreBindings } from './hooks/use-application-store-bindings';
import type { SourceQueryWorkspace, SourceQueryWorkspaceSnapshot } from './source-query-workspace';

export function sourceQueryApplicationBindings(
  base: ReturnType<typeof useApplicationStoreBindings>,
  snapshot: SourceQueryWorkspaceSnapshot,
  workspace: SourceQueryWorkspace,
  select: SourceQueryWorkspace['select'] = workspace.select,
  selectSet: SourceQueryWorkspace['selectSet'] = workspace.selectSet,
) {
  return {
    ...base,
    rootId: null,
    rootPath: 'Toutes les sources',
    libraryStatus: snapshot.error
      ? ('error' as const)
      : snapshot.opening
        ? ('selecting' as const)
        : ('ready' as const),
    catalogTotal: snapshot.page?.catalogTotal ?? 0,
    libraryTotal: snapshot.page?.total ?? 0,
    browseWindowOffset: snapshot.page?.offset ?? 0,
    browseWindowLimit: snapshot.page?.items.length ?? 0,
    catalogRevision: snapshot.page?.revision ?? 0,
    assets: snapshot.assets,
    selectedLocationKey: snapshot.selection.selectedLocationKey,
    selectedLocationKeys: snapshot.selection.selectedLocationKeys,
    libraryError: snapshot.error,
    selectLocation: select,
    selectLocationSet: selectSet,
    moveSelection: workspace.moveSelection,
    moveSelectionToBoundary: workspace.moveBoundary,
    moveActiveWithinSelection: workspace.moveActive,
    moveActiveToSelectionBoundary: workspace.moveActiveBoundary,
    selectAllAssets: workspace.selectAll,
  };
}
