import { type BrowseClassificationFilter, type ViewportSyncResult } from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useRef, useState } from 'react';

import { ApplicationDeferredSurfaces } from './components/application-deferred-surfaces';
import { ApplicationFrame } from './components/application-frame';
import { ApplicationInspector } from './components/application-inspector';
import { ApplicationStatusBar } from './components/application-status-bar';
import { ApplicationToolbar } from './components/application-toolbar';
import { ApplicationWorkspace } from './components/application-workspace';
import { LibrarySidebar } from './components/library-sidebar';
import { SpatialViewDock } from './components/spatial-view-dock';
import { ViewportRegion } from './components/viewport-region';
import { BROWSE_WINDOW_PAGE_SIZE } from './hooks/browse-window-scheduling';
import { useApplicationShortcuts } from './hooks/use-application-shortcuts';
import { useApplicationCommandPalette } from './hooks/use-application-command-palette';
import { useApplicationDiagnostics } from './hooks/use-application-diagnostics';
import { useApplicationStoreBindings } from './hooks/use-application-store-bindings';
import { useAssetClassificationEditor } from './hooks/use-asset-classification-editor';
import { useAssetGeometryEditor } from './hooks/use-asset-geometry-editor';
import { useBrowseClassificationFilter } from './hooks/use-browse-classification-filter';
import { useBrowsePageWindow } from './hooks/use-browse-page-window';
import { useFocusNavigation } from './hooks/use-focus-navigation';
import { useLibraryFolderIntake } from './hooks/use-library-folder-intake';
import { useLibraryScanController } from './hooks/use-library-scan-controller';
import { useLibrarySelectionView } from './hooks/use-library-selection-view';
import { useLastLibraryRestore } from './hooks/use-last-library-restore';
import { useLibraryWatchRefresh } from './hooks/use-library-watch-refresh';
import { useMediaPreviewPipeline } from './hooks/use-media-preview-pipeline';
import { useRenameSession, type RenameSession } from './hooks/use-rename-session';
import {
  chooseLibraryFolder,
  openLastLibrary,
  openSampleLibrary,
  readBrowsePage,
  scanLibraryFolder,
} from './services/library-service';
import { resetViewportCamera, revealViewportItem } from './services/viewport-service';
import { useLibraryStore } from './stores/use-library-store';

const EMPTY_RENDERER_STATE: ViewportSyncResult = {
  ready: false,
  backend: 'initializing',
  adapter: 'Waiting for native surface',
  rendererGeneration: 0,
  instanceCount: 50_000,
  frameIndex: 0,
  lastFrameCpuMs: 0,
};

function runLibraryScan(
  folderGrantId: string,
  onProgress: Parameters<typeof scanLibraryFolder>[1],
  signal: AbortSignal,
) {
  return Effect.runPromise(scanLibraryFolder(folderGrantId, onProgress), { signal });
}

function readInitialScanPage(scanRootId: string) {
  return readBrowsePage(scanRootId, 0, BROWSE_WINDOW_PAGE_SIZE);
}

function readFilteredBrowsePage(rootId: string, filter: BrowseClassificationFilter) {
  return readBrowsePage(rootId, 0, BROWSE_WINDOW_PAGE_SIZE, filter);
}

export function App() {
  const stores = useApplicationStoreBindings();
  const { enterFocus, selectLocation } = stores;
  useLastLibraryRestore(openLastLibrary);
  useLibraryWatchRefresh();
  const [rendererState, setRendererState] = useState(EMPTY_RENDERER_STATE);
  const renameSessionRef = useRef<RenameSession | null>(null);
  const browse = useBrowseClassificationFilter({
    rootId: stores.rootId,
    libraryStatus: stores.libraryStatus,
    catalogRevision: stores.catalogRevision,
    readPage: readFilteredBrowsePage,
  });
  const isLibraryScanBlocked = useCallback(() => renameSessionRef.current !== null, []);
  const scan = useLibraryScanController({
    rootAvailable: stores.rootId !== null,
    isBlocked: isLibraryScanBlocked,
    runScan: runLibraryScan,
    readInitialPage: readInitialScanPage,
    onPrepare: browse.reset,
  });
  const intake = useLibraryFolderIntake({
    rootAvailable: stores.rootId !== null,
    isBlocked: isLibraryScanBlocked,
    chooseFolder: chooseLibraryFolder,
    openSamples: openSampleLibrary,
    ingestFolderGrant: scan.ingestFolderGrant,
  });
  const selection = useLibrarySelectionView(
    stores.assets,
    stores.selectedLocationKey,
    stores.selectedLocationKeys,
  );
  const focusNavigation = useFocusNavigation({
    rootId: stores.rootId,
    total: stores.libraryTotal,
    filter: browse.filter,
    selectedLayoutIndex: selection.selectedAsset?.layoutIndex ?? null,
  });
  const comparisonInspectionActive =
    stores.layoutMode === 'compare' ||
    (stores.layoutMode === 'focus' && stores.focusReturnMode === 'compare');
  const comparisonActiveIndex = stores.selectedLocationKey
    ? stores.selectedLocationKeys.indexOf(stores.selectedLocationKey)
    : -1;
  const activePosition = comparisonInspectionActive
    ? comparisonActiveIndex >= 0
      ? comparisonActiveIndex
      : null
    : (selection.selectedAsset?.layoutIndex ?? null);
  const activeTotal = comparisonInspectionActive ? stores.selectedLocationKeys.length : stores.libraryTotal;
  const navigateActive = comparisonInspectionActive
    ? stores.moveActiveWithinSelection
    : focusNavigation.navigate;
  const navigateActiveBoundary = comparisonInspectionActive
    ? stores.moveActiveToSelectionBoundary
    : focusNavigation.navigateBoundary;
  const rename = useRenameSession({
    rootId: stores.rootId,
    selectedAssets: selection.selectedAssets,
    inspectorVisible: stores.inspectorVisible,
    browseFilter: browse.filter,
    sessionRef: renameSessionRef,
    invalidateLibraryScan: scan.invalidateLibraryScan,
    setLibraryStatus: stores.setLibraryStatus,
    toggleInspector: stores.toggleInspector,
    reconcileRenameRefresh: stores.reconcileRenameRefresh,
  });
  const classification = useAssetClassificationEditor({
    selectedLocationKey: stores.selectedLocationKey,
    selectedContentAssets: selection.selectedContentAssets,
  });
  const geometry = useAssetGeometryEditor({
    selectedLocationKey: stores.selectedLocationKey,
    selectedAsset: selection.selectedAsset,
    selectedContentAssets: selection.selectedContentAssets,
  });
  const palette = useApplicationCommandPalette({
    renameActive: rename.session !== null,
    selectedCount: selection.selectedAssets.length,
    onOpenFolder: intake.openFolder,
    onOpenSamples: intake.openSamples,
    onOpenRename: rename.open,
    onRotate: geometry.rotate,
    onSetCrop: geometry.setCrop,
  });

  const collections = [['Toutes les images', stores.catalogTotal.toLocaleString('fr-FR')]] as const;

  const handleRevealSelectionFromShortcut = useCallback(() => {
    const itemId = useLibraryStore.getState().selectedLocationKey;
    if (!itemId) return;
    void revealViewportItem({ itemId })
      .then(setRendererState)
      .catch((error: unknown) => console.error('Viewport reveal failed', error));
  }, []);

  useApplicationShortcuts({
    commandPaletteOpen: palette.open,
    cropDraftActive: geometry.draft !== null,
    layoutMode: stores.layoutMode,
    renameActive: rename.session !== null,
    selectedLocationKey: stores.selectedLocationKey,
    selectedAssetCount: selection.selectedAssets.length,
    selectedContentAssets: selection.selectedContentAssets,
    onSetCommandPaletteOpen: palette.setOpen,
    onToggleDiagnosticConsole: stores.toggleDiagnosticConsole,
    onDiscardCrop: geometry.discardCrop,
    onEnterCompare: stores.enterCompare,
    onExitCompare: stores.exitCompare,
    onEnterFocus: stores.enterFocus,
    onExitFocus: stores.exitFocus,
    onApplyCrop: geometry.applyCrop,
    onRotate: geometry.rotate,
    onClassificationChange: classification.change,
    onSelectAll: stores.selectAllAssets,
    onNavigateFocus: navigateActive,
    onNavigateFocusBoundary: navigateActiveBoundary,
    onMoveSelection: stores.moveSelection,
    onMoveSelectionToBoundary: stores.moveSelectionToBoundary,
    onRevealSelection: handleRevealSelectionFromShortcut,
  });

  const handleRendererStateChange = useCallback((result: ViewportSyncResult) => {
    setRendererState(result);
  }, []);

  useMediaPreviewPipeline({
    assets: stores.assets,
    layoutMode: stores.layoutMode,
    activeItemId: stores.selectedLocationKey,
    selectedItemIds: stores.selectedLocationKeys,
    rendererGeneration: rendererState.rendererGeneration,
    onViewportSync: handleRendererStateChange,
  });

  useBrowsePageWindow({
    rootId: stores.rootId,
    total: stores.libraryTotal,
    layoutMode: stores.layoutMode,
    loadedOffset: stores.browseWindowOffset,
    loadedLimit: stores.browseWindowLimit,
    catalogRevision: stores.catalogRevision,
    filter: browse.filter,
    onPage: stores.setBrowseWindow,
  });

  const activateFocus = useCallback(
    (itemId: string) => {
      selectLocation(itemId, 'replace');
      enterFocus();
    },
    [enterFocus, selectLocation],
  );

  const diagnostics = useApplicationDiagnostics(rendererState);

  return (
    <ApplicationFrame
      layoutMode={stores.layoutMode}
      interfaceMode={stores.interfaceMode}
      theme={stores.theme}
      diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
    >
      <ApplicationToolbar
        layoutMode={stores.layoutMode}
        interfaceMode={stores.interfaceMode}
        theme={stores.theme}
        selectedLocationKey={stores.selectedLocationKey}
        selectedLocationCount={stores.selectedLocationKeys.length}
        activePosition={activePosition}
        activeTotal={activeTotal}
        navigationScope={comparisonInspectionActive ? 'selection' : 'library'}
        libraryStatus={stores.libraryStatus}
        renameActive={rename.session !== null}
        commandPaletteOpen={palette.open}
        onNavigateFocus={navigateActive}
        onSelectLayout={stores.setLayoutMode}
        onEnterCompare={stores.enterCompare}
        onExitCompare={stores.exitCompare}
        onEnterFocus={stores.enterFocus}
        onExitFocus={stores.exitFocus}
        onOpenFolder={() => void intake.openFolder()}
        onOpenCommandPalette={() => palette.setOpen(true)}
        onResetCamera={() => void resetViewportCamera()}
        onSetTheme={stores.setTheme}
        onToggleInterfaceMode={stores.toggleInterfaceMode}
      />

      <ApplicationWorkspace
        interfaceMode={stores.interfaceMode}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        sidebar={
          <LibrarySidebar
            visible={stores.sidebarVisible}
            interfaceMode={stores.interfaceMode}
            collections={collections}
            rootPath={stores.rootPath}
            filter={browse.filter}
            filteredTotal={stores.libraryTotal}
            catalogTotal={stores.catalogTotal}
            filterLoading={browse.loading}
            filterError={browse.error}
            filterDisabled={!stores.rootId || stores.libraryStatus !== 'ready' || rename.session !== null}
            openDisabled={rename.session !== null}
            setFilter={browse.setFilter}
            onOpenFolder={() => void intake.openFolder()}
          />
        }
        viewport={
          <ViewportRegion
            layoutMode={stores.layoutMode}
            theme={stores.theme}
            assets={stores.assets}
            totalAssets={stores.libraryTotal}
            windowOffset={stores.browseWindowOffset}
            windowLimit={stores.browseWindowLimit}
            selectedItemIds={stores.selectedLocationKeys}
            activeItemId={stores.selectedLocationKey}
            cropPreview={geometry.cropPreview}
            onItemSelect={stores.selectLocation}
            onItemActivate={activateFocus}
            onOpenFolder={() => void intake.openFolder()}
            onOpenSamples={() => void intake.openSamples()}
            dropHover={intake.dropHover}
            onCropPreviewChange={geometry.updateCropPreview}
            onRendererStateChange={handleRendererStateChange}
          />
        }
        dock={
          <SpatialViewDock
            layoutMode={stores.layoutMode}
            selectedLocationKey={stores.selectedLocationKey}
            selectedLocationCount={stores.selectedLocationKeys.length}
            activePosition={activePosition}
            activeTotal={activeTotal}
            navigationScope={comparisonInspectionActive ? 'selection' : 'library'}
            commandPaletteOpen={palette.open}
            onNavigateFocus={navigateActive}
            onSelectLayout={stores.setLayoutMode}
            onEnterCompare={stores.enterCompare}
            onExitCompare={stores.exitCompare}
            onEnterFocus={stores.enterFocus}
            onExitFocus={stores.exitFocus}
            onOpenCommandPalette={() => palette.setOpen(true)}
            onResetCamera={() => void resetViewportCamera()}
          />
        }
        inspector={
          <ApplicationInspector
            visible={stores.inspectorVisible}
            rootId={stores.rootId}
            layoutMode={stores.layoutMode}
            renameSession={rename.session}
            latestRenameOperation={rename.latestOperation}
            selectedAsset={selection.selectedAsset}
            selectedAssetCount={selection.selectedAssets.length}
            selectedLocationCount={stores.selectedLocationKeys.length}
            cropDisplayAsset={geometry.displayAsset}
            cropDraft={geometry.draft}
            geometrySaving={geometry.saving}
            geometryError={geometry.error}
            classificationSaving={classification.saving}
            classificationError={classification.error}
            selectionLabelRef={rename.selectionLabelRef}
            renameOpenTriggerRef={rename.renameOpenTriggerRef}
            renameHistoryTriggerRef={rename.renameHistoryTriggerRef}
            onOpenRename={rename.open}
            onOpenRenameHistory={rename.openHistory}
            onCloseRename={rename.close}
            onRenameCompleted={rename.completed}
            onRenameResumeCompleted={rename.resumeCompleted}
            onRenameResumeInvalidated={rename.resumeInvalidated}
            onRefreshRenameHistory={rename.refreshHistory}
            onRotate={geometry.rotate}
            onStraightenChange={geometry.setStraighten}
            onSetFreeCrop={geometry.setFreeCrop}
            onSetCrop={geometry.setCrop}
            onCancelCrop={geometry.cancelCrop}
            onApplyCrop={geometry.applyCrop}
            onClassificationChange={classification.change}
          />
        }
      />

      <ApplicationDeferredSurfaces
        diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
        diagnosticSnapshot={diagnostics.snapshot}
        commandPaletteOpen={palette.open}
        theme={stores.theme}
        query={palette.query}
        commands={palette.commands}
        rootAvailable={stores.rootId !== null}
        librarySearch={palette.search}
        onPaletteOpenChange={palette.changeOpen}
        onQueryChange={palette.setQuery}
        onRunCommand={palette.runCommand}
        onOpenAsset={palette.openAsset}
      />

      <ApplicationStatusBar
        diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
        diagnosticErrorCount={diagnostics.errorCount}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        libraryStatus={stores.libraryStatus}
        scanProgress={stores.scanProgress}
        scanSummary={stores.scanSummary}
        libraryError={stores.libraryError}
        focusNavigationError={focusNavigation.error}
        scanIssueCount={stores.scanIssues.length}
        mediaWorkerFailure={stores.mediaWorkerFailure}
        mediaWorkerStatus={stores.mediaWorkerStatus}
        libraryTotal={stores.libraryTotal}
        rendererState={rendererState}
        onToggleDiagnosticConsole={stores.toggleDiagnosticConsole}
        onToggleSidebar={stores.toggleSidebar}
        onToggleInspector={stores.toggleInspector}
        onCancelLibraryScan={scan.cancelLibraryScan}
        onRetryFailedPreviews={stores.retryFailedPreviews}
        onRestartMediaWorker={() => void palette.restartWorker()}
      />
    </ApplicationFrame>
  );
}
