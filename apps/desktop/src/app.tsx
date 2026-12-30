import {
  type BrowseClassificationFilter,
  type CanvasPositionBatchUpdate,
  type ViewportSyncResult,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useEffect, useRef, useState } from 'react';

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
import { useLibrarySwitcher } from './hooks/use-library-switcher';
import { useManualCollections } from './hooks/use-manual-collections';
import { useLastLibraryRestore } from './hooks/use-last-library-restore';
import { useLibraryWatchRefresh } from './hooks/use-library-watch-refresh';
import { useMediaPreviewPipeline } from './hooks/use-media-preview-pipeline';
import { useRenameSession, type RenameSession } from './hooks/use-rename-session';
import {
  chooseLibraryFolder,
  listRecentLibraries,
  openLibrary,
  openLastLibrary,
  openSampleLibrary,
  readBrowsePage,
  scanLibraryFolder,
  setLibraryCanvasPositions,
} from './services/library-service';
import { applyViewportInput, resetViewportCamera, revealViewportItem } from './services/viewport-service';
import { useLibraryStore } from './stores/use-library-store';
import type { ChromePreset, UiPreferences } from './stores/use-ui-store';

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

export function App() {
  const stores = useApplicationStoreBindings();
  const { enterFocus, selectLocation } = stores;
  useLastLibraryRestore(openLastLibrary);
  useLibraryWatchRefresh();
  const [rendererState, setRendererState] = useState(EMPTY_RENDERER_STATE);
  const renameSessionRef = useRef<RenameSession | null>(null);
  const canvasPositionGenerationsRef = useRef(new Map<string, number>());
  const isLibraryScanBlocked = useCallback(() => renameSessionRef.current !== null, []);
  const isLibrarySwitchBlocked = useCallback(() => {
    const status = useLibraryStore.getState().status;
    return renameSessionRef.current !== null || status === 'selecting' || status === 'scanning';
  }, []);
  const collections = useManualCollections({
    rootId: stores.rootId,
    libraryStatus: stores.libraryStatus,
    catalogRevision: stores.catalogRevision,
    selectedLocationKeys: stores.selectedLocationKeys,
    isBlocked: isLibrarySwitchBlocked,
  });
  const readScopedBrowsePage = useCallback(
    (rootId: string, filter: BrowseClassificationFilter) =>
      readBrowsePage(rootId, 0, BROWSE_WINDOW_PAGE_SIZE, filter, collections.activeCollectionId),
    [collections.activeCollectionId],
  );
  const browse = useBrowseClassificationFilter({
    rootId: stores.rootId,
    libraryStatus: stores.libraryStatus,
    catalogRevision: stores.catalogRevision,
    readPage: readScopedBrowsePage,
  });
  const favoriteOnly = browse.filter.favoriteOnly;
  const setBrowseFilter = browse.setFilter;
  const resetBrowse = browse.reset;
  const selectCollection = collections.select;

  useEffect(() => {
    if (stores.favoritesVisible || !favoriteOnly) return;
    setBrowseFilter((current) => ({ ...current, favoriteOnly: false }));
  }, [favoriteOnly, setBrowseFilter, stores.favoritesVisible]);
  const prepareLibraryChange = useCallback(() => {
    resetBrowse();
    selectCollection(null);
  }, [resetBrowse, selectCollection]);
  const librarySwitcher = useLibrarySwitcher({
    rootId: stores.rootId,
    status: stores.libraryStatus,
    isBlocked: isLibrarySwitchBlocked,
    list: listRecentLibraries,
    open: openLibrary,
    beforeSwitch: prepareLibraryChange,
  });
  const scan = useLibraryScanController({
    rootAvailable: stores.rootId !== null,
    isBlocked: isLibraryScanBlocked,
    runScan: runLibraryScan,
    readInitialPage: readInitialScanPage,
    onPrepare: prepareLibraryChange,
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
    collectionId: collections.activeCollectionId,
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
    browseCollectionId: collections.activeCollectionId,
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
  const setPaletteOpen = palette.setOpen;
  const setPreferencesOpen = stores.setPreferencesOpen;
  const setDiagnosticConsoleOpen = stores.setDiagnosticConsoleOpen;
  const applyChromePreset = stores.applyChromePreset;

  const handleRevealSelectionFromShortcut = useCallback(() => {
    const itemId = useLibraryStore.getState().selectedLocationKey;
    if (!itemId) return;
    void revealViewportItem({ itemId })
      .then(setRendererState)
      .catch((error: unknown) => console.error('Viewport reveal failed', error));
  }, []);

  const handleZoom = useCallback(
    (direction: -1 | 1) => {
      const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
      if (!viewport) return;
      const rect = viewport.getBoundingClientRect();
      void applyViewportInput({
        events: [
          {
            type: 'zoom',
            x: rect.width * 0.5,
            y: rect.height * 0.5,
            deltaLog2: direction * 0.25 * stores.zoomSensitivity,
          },
        ],
      })
        .then((result) => setRendererState(result.viewport))
        .catch((error: unknown) => console.error('Viewport zoom failed', error));
    },
    [stores.zoomSensitivity],
  );

  const handlePreferencesOpenChange = useCallback(
    (open: boolean) => {
      if (open) setPaletteOpen(false);
      setPreferencesOpen(open);
    },
    [setPaletteOpen, setPreferencesOpen],
  );

  const handleChromePreset = useCallback(
    (preset: ChromePreset) => {
      if (preset !== 'balanced') setDiagnosticConsoleOpen(false);
      applyChromePreset(preset);
    },
    [applyChromePreset, setDiagnosticConsoleOpen],
  );

  useApplicationShortcuts({
    commandPaletteOpen: palette.open,
    preferencesOpen: stores.preferencesOpen,
    cropDraftActive: geometry.draft !== null,
    layoutMode: stores.layoutMode,
    renameActive: rename.session !== null,
    selectedLocationKey: stores.selectedLocationKey,
    selectedAssetCount: selection.selectedAssets.length,
    selectedContentAssets: selection.selectedContentAssets,
    shortcutBindings: stores.shortcutBindings,
    onSetCommandPaletteOpen: palette.setOpen,
    onSetPreferencesOpen: handlePreferencesOpenChange,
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
    onZoom: handleZoom,
  });

  const handleRendererStateChange = useCallback((result: ViewportSyncResult) => {
    setRendererState(result);
  }, []);

  const handleCanvasPositionChange = useCallback(
    (update: CanvasPositionBatchUpdate, anchorLocationKey: string) => {
      const state = useLibraryStore.getState();
      if (state.rootId !== update.rootId || update.positions.length === 0) return;
      const assetsByLocation = new Map(state.assets.map((asset) => [asset.locationKey, asset] as const));
      if (update.positions.some((position) => !assetsByLocation.has(position.locationKey))) return;
      const previousPositions = update.positions.map((position) => ({
        locationKey: position.locationKey,
        rect: assetsByLocation.get(position.locationKey)?.canvasRect ?? null,
      }));
      const generations = canvasPositionGenerationsRef.current;
      const commitGenerations = new Map<string, number>();
      for (const position of update.positions) {
        const generation = (generations.get(position.locationKey) ?? 0) + 1;
        generations.set(position.locationKey, generation);
        commitGenerations.set(position.locationKey, generation);
      }
      if (!state.selectedLocationKeys.includes(anchorLocationKey)) {
        state.selectLocation(anchorLocationKey, 'replace');
      }
      state.updateCanvasPositions(update.positions);
      void setLibraryCanvasPositions(update)
        .then((persisted) => {
          const current = useLibraryStore.getState();
          if (current.rootId !== persisted.rootId) return;
          current.updateCanvasPositions(
            persisted.positions.filter(
              (position) =>
                canvasPositionGenerationsRef.current.get(position.locationKey) ===
                commitGenerations.get(position.locationKey),
            ),
          );
        })
        .catch((error: unknown) => {
          const current = useLibraryStore.getState();
          if (current.rootId === update.rootId) {
            current.updateCanvasPositions(
              previousPositions.filter(
                (position) =>
                  canvasPositionGenerationsRef.current.get(position.locationKey) ===
                  commitGenerations.get(position.locationKey),
              ),
            );
          }
          console.error('Canvas position persistence failed', error);
        });
    },
    [],
  );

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
    collectionId: collections.activeCollectionId,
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

  const preferences: UiPreferences = {
    interfaceMode: stores.interfaceMode,
    theme: stores.theme,
    themeStyle: stores.themeStyle,
    fontFamily: stores.fontFamily,
    fontScale: stores.fontScale,
    sidebarVisible: stores.sidebarVisible,
    inspectorVisible: stores.inspectorVisible,
    toolbarVisible: stores.toolbarVisible,
    statusBarVisible: stores.statusBarVisible,
    spatialDockVisible: stores.spatialDockVisible,
    collectionsVisible: stores.collectionsVisible,
    favoritesVisible: stores.favoritesVisible,
    editingControlsVisible: stores.editingControlsVisible,
    rotationControlsVisible: stores.rotationControlsVisible,
    zoomControlsVisible: stores.zoomControlsVisible,
    zoomSensitivity: stores.zoomSensitivity,
    qualityMode: stores.qualityMode,
    shortcutBindings: stores.shortcutBindings,
  };

  return (
    <ApplicationFrame
      layoutMode={stores.layoutMode}
      interfaceMode={stores.interfaceMode}
      theme={stores.theme}
      themeStyle={stores.themeStyle}
      fontFamily={stores.fontFamily}
      fontScale={stores.fontScale}
      toolbarVisible={stores.toolbarVisible}
      statusBarVisible={stores.statusBarVisible}
      diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
    >
      <ApplicationToolbar
        visible={stores.toolbarVisible}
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
        preferencesOpen={stores.preferencesOpen}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        zoomControlsVisible={stores.zoomControlsVisible}
        onNavigateFocus={navigateActive}
        onSelectLayout={stores.setLayoutMode}
        onEnterCompare={stores.enterCompare}
        onExitCompare={stores.exitCompare}
        onEnterFocus={stores.enterFocus}
        onExitFocus={stores.exitFocus}
        onOpenFolder={() => void intake.openFolder()}
        onOpenCommandPalette={() => palette.setOpen(true)}
        onOpenPreferences={() => handlePreferencesOpenChange(true)}
        onResetCamera={() => void resetViewportCamera()}
        onSetTheme={stores.setTheme}
        onToggleSidebar={stores.toggleSidebar}
        onToggleInspector={stores.toggleInspector}
        onToggleInterfaceMode={stores.toggleInterfaceMode}
        onZoom={handleZoom}
      />

      <ApplicationWorkspace
        interfaceMode={stores.interfaceMode}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        spatialDockVisible={stores.spatialDockVisible}
        sidebar={
          <LibrarySidebar
            visible={stores.sidebarVisible}
            interfaceMode={stores.interfaceMode}
            collectionsVisible={stores.collectionsVisible}
            favoritesVisible={stores.favoritesVisible}
            collections={collections.collections}
            activeCollectionId={collections.activeCollectionId}
            collectionsLoading={collections.loading}
            collectionsError={collections.error}
            busyCollectionId={collections.busyCollectionId}
            selectedLocationCount={stores.selectedLocationKeys.length}
            rootId={stores.rootId}
            rootPath={stores.rootPath}
            recentLibraries={librarySwitcher.libraries}
            recentLibrariesLoading={librarySwitcher.loading}
            recentLibrariesError={librarySwitcher.error}
            switchingRootId={librarySwitcher.switchingRootId}
            filter={browse.filter}
            filteredTotal={stores.libraryTotal}
            catalogTotal={stores.catalogTotal}
            filterLoading={browse.loading}
            filterError={browse.error}
            filterDisabled={!stores.rootId || stores.libraryStatus !== 'ready' || rename.session !== null}
            openDisabled={
              rename.session !== null ||
              stores.libraryStatus === 'selecting' ||
              stores.libraryStatus === 'scanning'
            }
            setFilter={browse.setFilter}
            onSelectCollection={collections.select}
            onCreateCollection={collections.create}
            onAddSelectionToCollection={collections.addSelection}
            onRemoveSelectionFromCollection={collections.removeSelection}
            onDeleteCollection={collections.deleteCollection}
            onOpenFolder={() => void intake.openFolder()}
            onSwitchLibrary={(rootId) => void librarySwitcher.switchTo(rootId)}
          />
        }
        viewport={
          <ViewportRegion
            layoutMode={stores.layoutMode}
            theme={stores.theme}
            qualityMode={stores.qualityMode}
            assets={stores.assets}
            totalAssets={stores.libraryTotal}
            windowOffset={stores.browseWindowOffset}
            windowLimit={stores.browseWindowLimit}
            selectedItemIds={stores.selectedLocationKeys}
            activeItemId={stores.selectedLocationKey}
            cropPreview={geometry.cropPreview}
            zoomSensitivity={stores.zoomSensitivity}
            onItemSelect={stores.selectLocation}
            onItemActivate={activateFocus}
            onOpenFolder={() => void intake.openFolder()}
            onOpenSamples={() => void intake.openSamples()}
            dropHover={intake.dropHover}
            onCropPreviewChange={geometry.updateCropPreview}
            onCanvasPositionChange={handleCanvasPositionChange}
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
            preferencesOpen={stores.preferencesOpen}
            zoomControlsVisible={stores.zoomControlsVisible}
            onNavigateFocus={navigateActive}
            onSelectLayout={stores.setLayoutMode}
            onEnterCompare={stores.enterCompare}
            onExitCompare={stores.exitCompare}
            onEnterFocus={stores.enterFocus}
            onExitFocus={stores.exitFocus}
            onOpenCommandPalette={() => palette.setOpen(true)}
            onOpenPreferences={() => handlePreferencesOpenChange(true)}
            onResetCamera={() => void resetViewportCamera()}
            onRevealSelection={handleRevealSelectionFromShortcut}
            onZoom={handleZoom}
          />
        }
        inspector={
          <ApplicationInspector
            visible={stores.inspectorVisible}
            editingControlsVisible={stores.editingControlsVisible}
            rotationControlsVisible={stores.rotationControlsVisible}
            favoritesVisible={stores.favoritesVisible}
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
        preferencesOpen={stores.preferencesOpen}
        preferences={preferences}
        theme={stores.theme}
        themeStyle={stores.themeStyle}
        query={palette.query}
        commands={palette.commands}
        rootAvailable={stores.rootId !== null}
        librarySearch={palette.search}
        onCloseDiagnosticConsole={() => stores.setDiagnosticConsoleOpen(false)}
        onPaletteOpenChange={palette.changeOpen}
        onQueryChange={palette.setQuery}
        onRunCommand={palette.runCommand}
        onOpenAsset={palette.openAsset}
        onPreferencesOpenChange={handlePreferencesOpenChange}
        onUpdatePreferences={stores.updatePreferences}
        onSetShortcut={stores.setShortcutBinding}
        onApplyChromePreset={handleChromePreset}
        onResetPreferences={stores.resetPreferences}
      />

      <ApplicationStatusBar
        visible={stores.statusBarVisible}
        preferencesOpen={stores.preferencesOpen}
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
        onOpenPreferences={() => handlePreferencesOpenChange(true)}
        onCancelLibraryScan={scan.cancelLibraryScan}
        onRetryFailedPreviews={stores.retryFailedPreviews}
        onRestartMediaWorker={() => void palette.restartWorker()}
      />
    </ApplicationFrame>
  );
}
