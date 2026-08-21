import {
  type BrowseClassificationFilter,
  type LayoutMode,
  type ViewportSyncResult,
} from '@infinite-viewer/contracts';
import { ViewerTooltipProvider } from '@infinite-viewer/ui';
import { viewerLightTheme, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Effect } from 'effect';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { ApplicationInspector } from './components/application-inspector';
import { ApplicationStatusBar } from './components/application-status-bar';
import { ApplicationToolbar } from './components/application-toolbar';
import { CommandPalette } from './components/command-palette';
import { DiagnosticConsole } from './components/diagnostic-console';
import { LibrarySidebar } from './components/library-sidebar';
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

const WEBVIEW_READY_MS = performance.now();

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

const styles = stylex.create({
  root: {
    width: '100%',
    height: '100%',
    display: 'grid',
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) ${viewerTokens.statusHeight}`,
    backgroundColor: viewerTokens.canvas,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
  },
  rootWithJournal: {
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) 220px ${viewerTokens.statusHeight}`,
  },
  workspace: {
    display: 'grid',
    gridTemplateColumns: `${viewerTokens.sidebarWidth} minmax(0, 1fr) ${viewerTokens.inspectorWidth}`,
    minWidth: 0,
    minHeight: 0,
  },
  noSidebar: {
    gridTemplateColumns: `0 minmax(0, 1fr) ${viewerTokens.inspectorWidth}`,
  },
  noInspector: {
    gridTemplateColumns: `${viewerTokens.sidebarWidth} minmax(0, 1fr) 0`,
  },
  noSidePanels: {
    gridTemplateColumns: '0 minmax(0, 1fr) 0',
  },
});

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

  const collections = useMemo(
    () => [['Toutes les images', stores.catalogTotal.toLocaleString('fr-FR')]] as const,
    [stores.catalogTotal],
  );

  useEffect(() => {
    document.documentElement.dataset['theme'] = stores.theme;
  }, [stores.theme]);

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
    onEnterFocus: stores.enterFocus,
    onExitFocus: stores.exitFocus,
    onApplyCrop: geometry.applyCrop,
    onRotate: geometry.rotate,
    onClassificationChange: classification.change,
    onSelectAll: stores.selectAllAssets,
    onNavigateFocus: focusNavigation.navigate,
    onNavigateFocusBoundary: focusNavigation.navigateBoundary,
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

  const workspaceStyles = [
    styles.workspace,
    !stores.sidebarVisible && stores.inspectorVisible && styles.noSidebar,
    stores.sidebarVisible && !stores.inspectorVisible && styles.noInspector,
    !stores.sidebarVisible && !stores.inspectorVisible && styles.noSidePanels,
  ];
  const selectLayout = (mode: Exclude<LayoutMode, 'focus'>) => {
    stores.setLayoutMode(mode);
  };

  const activateFocus = useCallback(
    (itemId: string) => {
      selectLocation(itemId, 'replace');
      enterFocus();
    },
    [enterFocus, selectLocation],
  );

  const diagnostics = useApplicationDiagnostics(rendererState);

  return (
    <ViewerTooltipProvider>
      <div
        data-testid="atlas-app"
        data-layout-mode={stores.layoutMode}
        data-theme={stores.theme}
        data-webview-ready-ms={WEBVIEW_READY_MS}
        {...stylex.props(
          styles.root,
          stores.diagnosticConsoleOpen && styles.rootWithJournal,
          stores.theme === 'light' && viewerLightTheme,
        )}
      >
        <ApplicationToolbar
          layoutMode={stores.layoutMode}
          theme={stores.theme}
          selectedLocationKey={stores.selectedLocationKey}
          selectedLayoutIndex={selection.selectedAsset?.layoutIndex ?? null}
          libraryTotal={stores.libraryTotal}
          libraryStatus={stores.libraryStatus}
          renameActive={rename.session !== null}
          commandPaletteOpen={palette.open}
          onNavigateFocus={focusNavigation.navigate}
          onSelectLayout={selectLayout}
          onEnterFocus={stores.enterFocus}
          onExitFocus={stores.exitFocus}
          onOpenFolder={() => void intake.openFolder()}
          onOpenCommandPalette={() => palette.setOpen(true)}
          onResetCamera={() => void resetViewportCamera()}
          onSetTheme={stores.setTheme}
        />

        <div {...stylex.props(...workspaceStyles)}>
          <LibrarySidebar
            visible={stores.sidebarVisible}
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
        </div>

        {stores.diagnosticConsoleOpen ? <DiagnosticConsole snapshot={diagnostics.snapshot} /> : null}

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

        <CommandPalette
          open={palette.open}
          theme={stores.theme}
          query={palette.query}
          commands={palette.commands}
          rootAvailable={stores.rootId !== null}
          librarySearch={palette.search}
          onOpenChange={palette.changeOpen}
          onQueryChange={palette.setQuery}
          onRunCommand={palette.runCommand}
          onOpenAsset={palette.openAsset}
        />
      </div>
    </ViewerTooltipProvider>
  );
}
