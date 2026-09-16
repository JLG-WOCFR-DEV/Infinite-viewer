import {
  type BrowseClassificationFilter,
  type BrowseSort,
  type CanvasPositionBatchUpdate,
  type CanvasRect,
  type ViewportSyncResult,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { browseSortForRoot } from './browse-sort-model';
import { ApplicationContextStatus } from './components/application-context-status';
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
import { resolveFocusNavigateAvailability } from './hooks/focus-navigate-availability';
import { useApplicationShortcuts } from './hooks/use-application-shortcuts';
import { useApplicationCommandPalette } from './hooks/use-application-command-palette';
import { useApplicationDiagnostics } from './hooks/use-application-diagnostics';
import { useApplicationStoreBindings } from './hooks/use-application-store-bindings';
import { useAssetClassificationEditor } from './hooks/use-asset-classification-editor';
import { useAssetGeometryEditor } from './hooks/use-asset-geometry-editor';
import { useBrowseClassificationFilter } from './hooks/use-browse-classification-filter';
import { useBrowseFolders } from './hooks/use-browse-folders';
import { useBrowsePageWindow } from './hooks/use-browse-page-window';
import { useDisplayedPreviewDiagnostics } from './hooks/use-displayed-preview-diagnostics';
import { useFocusNavigation } from './hooks/use-focus-navigation';
import { useGridNavigation } from './hooks/use-grid-navigation';
import { useLastLibraryRestore } from './hooks/use-last-library-restore';
import { useLibraryFolderIntake } from './hooks/use-library-folder-intake';
import { useLibraryScanController } from './hooks/use-library-scan-controller';
import { useLibrarySelectionView } from './hooks/use-library-selection-view';
import { useLibrarySwitcher } from './hooks/use-library-switcher';
import { useLibraryWatchRefresh } from './hooks/use-library-watch-refresh';
import { useManualCollections } from './hooks/use-manual-collections';
import { useMediaPreviewPipeline } from './hooks/use-media-preview-pipeline';
import { usePhotoFileActions } from './hooks/use-photo-file-actions';
import { usePhotoInspectInfo } from './hooks/use-photo-inspect-info';
import { usePhotoSlideshow } from './hooks/use-photo-slideshow';
import { useRenameSession, type RenameSession } from './hooks/use-rename-session';
import { applyViewerSessionPage, useViewerSession } from './hooks/use-viewer-session';
import { setViewerWrap } from './services/viewer-service';
import {
  chooseLibraryFolder,
  listRecentLibraries,
  openLibrary,
  openSampleLibrary,
  readBrowsePage,
  scanLibraryFolder,
  setLibraryCanvasPositions,
} from './services/library-service';
import {
  applyViewportInput,
  resetViewportCamera,
  revealViewportItem,
  setViewportGridDensity,
  readViewportGridSnapshot,
  setViewportFocusInspect,
  setViewportFocusFitPolicy,
  setViewportKeepView,
  setPreviewCacheBudget,
} from './services/viewport-service';
import {
  canvasPositionsMatchingCommitGeneration,
  createCanvasHistory,
  historyPositionsForRedo,
  historyPositionsForUndo,
} from './stores/canvas-history';
import { useLibraryStore } from './stores/use-library-store';
import { useViewerStore } from './stores/use-viewer-store';
import {
  DEFAULT_GRID_TARGET_HEIGHT,
  MAX_GRID_TARGET_HEIGHT,
  MIN_GRID_TARGET_HEIGHT,
  focusFitMarginCss,
  previewCacheBudgetBytes,
  type ChromePreset,
  type UiPreferences,
} from './stores/use-ui-store';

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
  const { enterFocus, enterPreview, setFocusInspect, selectLocation } = stores;
  const viewer = useViewerSession();
  const viewerActive = useViewerStore((state) => state.snapshot !== null);
  const viewerCanPrevious = useViewerStore((state) => state.snapshot?.canPrevious ?? false);
  const viewerCanNext = useViewerStore((state) => state.snapshot?.canNext ?? false);
  const viewerIndex = useViewerStore((state) => state.snapshot?.index ?? null);
  const viewerTotal = useViewerStore((state) => state.snapshot?.total ?? null);
  useLastLibraryRestore();
  useLibraryWatchRefresh();
  const [rendererState, setRendererState] = useState(EMPTY_RENDERER_STATE);
  const renameSessionRef = useRef<RenameSession | null>(null);
  const [canvasPositionGenerationsRef] = useState(() => ({
    current: new Map<string, number>(),
  }));
  const [canvasHistoryRef] = useState(() => ({ current: createCanvasHistory() }));
  const canvasHistoryPlaybackRef = useRef(false);
  const isLibraryScanBlocked = useCallback(() => renameSessionRef.current !== null, []);
  const isLibrarySwitchBlocked = useCallback(() => {
    const status = useLibraryStore.getState().status;
    return renameSessionRef.current !== null || status === 'selecting' || status === 'scanning';
  }, []);
  const collections = useManualCollections({
    rootId: viewerActive ? null : stores.rootId,
    libraryStatus: viewerActive ? 'idle' : stores.libraryStatus,
    catalogRevision: stores.catalogRevision,
    selectedLocationKeys: stores.selectedLocationKeys,
    isBlocked: isLibrarySwitchBlocked,
  });
  const browseSort = browseSortForRoot(stores.browseSortByRoot, stores.rootId);
  const browseFolders = useBrowseFolders({
    rootId: stores.rootId,
    libraryStatus: stores.libraryStatus,
    catalogRevision: stores.catalogRevision,
    collectionId: collections.activeCollectionId,
  });
  const folderPrefix = browseFolders.folderPrefix;
  const setBrowseSort = useCallback(
    (sort: BrowseSort) => {
      if (!stores.rootId) return;
      stores.updatePreferences({
        browseSortByRoot: { ...stores.browseSortByRoot, [stores.rootId]: sort },
      });
    },
    [stores],
  );
  const readScopedBrowsePage = useCallback(
    (rootId: string, filter: BrowseClassificationFilter) =>
      readBrowsePage(
        rootId,
        0,
        BROWSE_WINDOW_PAGE_SIZE,
        filter,
        collections.activeCollectionId,
        browseSort,
        folderPrefix,
      ),
    [browseSort, collections.activeCollectionId, folderPrefix],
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
  useEffect(() => {
    canvasHistoryRef.current.clear();
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- rootId clears canvas undo when the library identity changes.
  }, [canvasHistoryRef, stores.rootId]);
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
  const catalogContext = useMemo(
    () =>
      stores.rootId
        ? {
            rootId: stores.rootId,
            collectionId: collections.activeCollectionId,
            filter: browse.filter,
            sort: browseSort,
            folderPrefix,
            revision: stores.catalogRevision,
          }
        : null,
    [
      browse.filter,
      browseSort,
      collections.activeCollectionId,
      folderPrefix,
      stores.catalogRevision,
      stores.rootId,
    ],
  );
  const selection = useLibrarySelectionView(
    stores.assets,
    stores.selectedLocationKey,
    stores.selectedLocationKeys,
  );
  const photoFiles = usePhotoFileActions(selection.selectedAsset, { onEmptyPhoto: stores.exitFocus });
  const inspectInfo = usePhotoInspectInfo(selection.selectedAsset, stores.inspectorVisible);
  const focusNavigation = useFocusNavigation({
    rootId: stores.rootId,
    total: stores.libraryTotal,
    filter: browse.filter,
    collectionId: collections.activeCollectionId,
    sort: browseSort,
    folderPrefix,
    selectedLayoutIndex: selection.selectedAsset?.layoutIndex ?? null,
    wrap: stores.wrapFolder,
  });
  const gridNavigation = useGridNavigation({
    rootId: stores.rootId,
    total: stores.libraryTotal,
    filter: browse.filter,
    collectionId: collections.activeCollectionId,
    sort: browseSort,
    folderPrefix,
    selectedLayoutIndex: selection.selectedAsset?.layoutIndex ?? null,
  });
  const setOrderedLocationKeys = stores.setOrderedLocationKeys;
  const libraryTotal = stores.libraryTotal;
  const layoutMode = stores.layoutMode;
  const gridTargetHeight = stores.gridTargetHeight;
  const zoomSensitivity = stores.zoomSensitivity;
  const updatePreferences = stores.updatePreferences;
  useEffect(() => {
    void setViewportGridDensity({ targetHeight: gridTargetHeight }).catch((error: unknown) => {
      console.error('Grid density restore failed', error);
    });
  }, [gridTargetHeight]);
  useEffect(() => {
    void setViewportKeepView({ keepView: stores.keepView }).catch((error: unknown) => {
      console.error('Keep view restore failed', error);
    });
  }, [stores.keepView]);
  const fitMarginCss = focusFitMarginCss({
    toolbarVisible: stores.toolbarVisible,
    statusBarVisible: stores.statusBarVisible,
  });
  const fitUpscaleSmall = stores.fitUpscaleSmall;
  useEffect(() => {
    void setViewportFocusFitPolicy({ marginCss: fitMarginCss, upscaleSmall: fitUpscaleSmall })
      .then(setRendererState)
      .catch((error: unknown) => {
        console.error('Focus fit policy restore failed', error);
      });
  }, [fitMarginCss, fitUpscaleSmall]);
  useEffect(() => {
    void setPreviewCacheBudget(previewCacheBudgetBytes(stores.previewCacheBudgetMib)).catch(
      (error: unknown) => {
        console.error('Preview cache budget restore failed', error);
      },
    );
  }, [stores.previewCacheBudgetMib]);
  useEffect(() => {
    void setViewerWrap(stores.wrapFolder)
      .then((page) => {
        if (page) applyViewerSessionPage(page);
      })
      .catch((error: unknown) => {
        console.error('Wrap restore failed', error);
      });
  }, [stores.wrapFolder]);
  useEffect(() => {
    if (!catalogContext) {
      setOrderedLocationKeys([]);
      return undefined;
    }
    let cancelled = false;
    const loadSnapshot = async () => {
      for (let attempt = 0; attempt < 8; attempt += 1) {
        if (cancelled) return;
        // oxlint-disable-next-line eslint/no-await-in-loop -- Native catalog identity list can arrive after the first scene.
        const snapshot = await readViewportGridSnapshot();
        if (cancelled) return;
        if (snapshot.total === libraryTotal) {
          setOrderedLocationKeys(snapshot.items.map((item) => item.locationKey));
          return;
        }
        // oxlint-disable-next-line eslint/no-await-in-loop -- Backoff until the native identity catalog is displayable.
        await new Promise((resolve) => {
          window.setTimeout(resolve, 40 * (attempt + 1));
        });
      }
    };
    void loadSnapshot().catch((error: unknown) => console.error('Grid snapshot failed', error));
    return () => {
      cancelled = true;
    };
  }, [catalogContext, libraryTotal, setOrderedLocationKeys]);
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
  const navigateAvailability = resolveFocusNavigateAvailability({
    session: viewerActive ? { canPrevious: viewerCanPrevious, canNext: viewerCanNext } : null,
    activePosition,
    activeTotal,
    wrap: !comparisonInspectionActive && stores.wrapFolder,
  });
  const navigatePreviousLabel = comparisonInspectionActive ? 'Image comparée précédente' : 'Image précédente';
  const navigateNextLabel = comparisonInspectionActive ? 'Image comparée suivante' : 'Image suivante';
  const keepView = stores.keepView;
  const [focusPrefetchDirection, setFocusPrefetchDirection] = useState<-1 | 0 | 1>(0);
  const photoPrefetchDirection = stores.layoutMode === 'focus' ? focusPrefetchDirection : 0;
  const navigateActive = comparisonInspectionActive
    ? stores.moveActiveWithinSelection
    : (delta: number) => {
        setFocusPrefetchDirection(delta > 0 ? 1 : -1);
        if (!keepView) setFocusInspect('fit');
        if (viewerActive) {
          void viewer.navigate(delta > 0 ? 'next' : 'previous');
          return;
        }
        focusNavigation.navigate(delta);
      };
  const navigateActiveBoundary = comparisonInspectionActive
    ? stores.moveActiveToSelectionBoundary
    : (boundary: 'first' | 'last') => {
        setFocusPrefetchDirection(boundary === 'last' ? 1 : -1);
        if (!keepView) setFocusInspect('fit');
        if (viewerActive) {
          void viewer.navigate(boundary);
          return;
        }
        focusNavigation.navigateBoundary(boundary);
      };
  usePhotoSlideshow({
    playing: stores.slideshowPlaying,
    layoutMode: stores.layoutMode,
    currentIndex: activePosition,
    total: activeTotal,
    wrap: stores.wrapFolder,
    shuffle: stores.slideshowShuffle && !viewerActive && !comparisonInspectionActive,
    intervalMs: stores.slideshowIntervalMs,
    onAdvanceTo: (index) => {
      setFocusPrefetchDirection(1);
      if (!keepView) setFocusInspect('fit');
      if (viewerActive) {
        void viewer.navigate('next');
        return;
      }
      if (comparisonInspectionActive) {
        stores.moveActiveWithinSelection(1);
        return;
      }
      focusNavigation.navigateTo(index);
    },
    onStop: stores.stopSlideshow,
  });
  const photoCounter =
    stores.photoCounterVisible && stores.layoutMode === 'focus' && !comparisonInspectionActive
      ? viewerActive && viewerIndex !== null && viewerTotal !== null && viewerTotal > 0
        ? { index: viewerIndex, total: viewerTotal }
        : activePosition !== null && activeTotal > 0
          ? { index: activePosition + 1, total: activeTotal }
          : null
      : null;
  const rename = useRenameSession({
    rootId: stores.rootId,
    selectedAssets: selection.selectedAssets,
    inspectorVisible: stores.inspectorVisible,
    browseFilter: browse.filter,
    browseCollectionId: collections.activeCollectionId,
    browseSort,
    browseFolderPrefix: folderPrefix,
    sessionRef: renameSessionRef,
    invalidateLibraryScan: scan.invalidateLibraryScan,
    setLibraryStatus: stores.setLibraryStatus,
    toggleInspector: stores.toggleInspector,
    reconcileRenameRefresh: stores.reconcileRenameRefresh,
  });
  const classification = useAssetClassificationEditor({
    rootId: stores.rootId,
    selectedLocationKey: stores.selectedLocationKey,
    selectedLocationKeys: stores.selectedLocationKeys,
    residentAssets: stores.assets,
  });
  const geometry = useAssetGeometryEditor({
    selectedLocationKey: stores.selectedLocationKey,
    selectedAsset: selection.selectedAsset,
    selectedContentAssets: selection.selectedContentAssets,
  });
  const handleResetCamera = useCallback(() => {
    if (layoutMode === 'grid') {
      updatePreferences({ gridTargetHeight: DEFAULT_GRID_TARGET_HEIGHT });
    }
    if (layoutMode === 'focus') {
      setFocusInspect('fit');
    }
    void resetViewportCamera()
      .then(setRendererState)
      .catch((error: unknown) => console.error('Viewport camera reset failed', error));
  }, [layoutMode, setFocusInspect, updatePreferences]);

  const handleFocusInspect = useCallback(
    (mode: 'fit' | 'actual', anchor?: readonly [number, number]) => {
      setFocusInspect(mode);
      void setViewportFocusInspect(anchor ? { mode, anchor } : { mode })
        .then(setRendererState)
        .catch((error: unknown) => console.error('Focus inspect change failed', error));
    },
    [setFocusInspect],
  );

  const palette = useApplicationCommandPalette({
    renameActive: rename.session !== null,
    selectedCount: selection.selectedAssets.length,
    onOpenFolder: intake.openFolder,
    onOpenImage: viewer.openImage,
    onOpenSamples: intake.openSamples,
    onOpenRename: rename.open,
    onRotate: geometry.rotate,
    onSetCrop: geometry.setCrop,
    onResetCamera: handleResetCamera,
    onFocusInspect: handleFocusInspect,
    onToggleNativeFullscreen: photoFiles.onToggleNativeFullscreen,
    onRevealInFileManager: photoFiles.onRevealInFileManager,
    onCopySelectionPath: photoFiles.onCopySelectionPath,
    onOpenDefault: photoFiles.onOpenDefault,
    onOpenWith: photoFiles.onOpenWith,
    onMoveToTrash: photoFiles.onMoveToTrash,
    onUndoTrash: photoFiles.onUndoTrash,
    onToggleShortcutHelp: stores.toggleShortcutHelp,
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
      if (layoutMode === 'grid') {
        const next = Math.min(
          MAX_GRID_TARGET_HEIGHT,
          Math.max(MIN_GRID_TARGET_HEIGHT, gridTargetHeight * 2 ** (direction * 0.25 * zoomSensitivity)),
        );
        updatePreferences({ gridTargetHeight: next });
        void setViewportGridDensity({ targetHeight: next })
          .then(setRendererState)
          .catch((error: unknown) => console.error('Grid density change failed', error));
        return;
      }
      const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
      if (!viewport) return;
      const rect = viewport.getBoundingClientRect();
      void applyViewportInput({
        events: [
          {
            type: 'zoom',
            x: rect.width * 0.5,
            y: rect.height * 0.5,
            deltaLog2: direction * 0.25 * zoomSensitivity,
          },
        ],
      })
        .then((result) => setRendererState(result.viewport))
        .catch((error: unknown) => console.error('Viewport zoom failed', error));
    },
    [gridTargetHeight, layoutMode, updatePreferences, zoomSensitivity],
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

  const handleRendererStateChange = useCallback((result: ViewportSyncResult) => {
    setRendererState(result);
  }, []);

  const handleCanvasPositionChange = useCallback(
    (
      update: CanvasPositionBatchUpdate,
      anchorLocationKey: string,
      previous: ReadonlyArray<{
        readonly locationKey: string;
        readonly rect: CanvasRect | null;
      }> = [],
    ) => {
      const state = useLibraryStore.getState();
      if (state.rootId !== update.rootId || update.positions.length === 0) return;
      const assetsByLocation = new Map(state.assets.map((asset) => [asset.locationKey, asset] as const));
      const previousByLocation = new Map(previous.map((entry) => [entry.locationKey, entry.rect] as const));
      const previousPositions = update.positions.map((position) => ({
        locationKey: position.locationKey,
        rect: previousByLocation.has(position.locationKey)
          ? (previousByLocation.get(position.locationKey) ?? null)
          : (assetsByLocation.get(position.locationKey)?.canvasRect ?? null),
      }));
      if (!canvasHistoryPlaybackRef.current) {
        canvasHistoryRef.current.push({
          rootId: update.rootId,
          positions: update.positions.flatMap((position, index) => {
            const after = position.rect;
            if (!after) return [];
            return [
              {
                locationKey: position.locationKey,
                before: previousPositions[index]?.rect ?? null,
                after,
              },
            ];
          }),
        });
      }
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
            canvasPositionsMatchingCommitGeneration(
              persisted.positions,
              canvasPositionGenerationsRef.current,
              commitGenerations,
            ),
          );
        })
        .catch((error: unknown) => {
          const current = useLibraryStore.getState();
          if (current.rootId === update.rootId) {
            current.updateCanvasPositions(
              canvasPositionsMatchingCommitGeneration(
                previousPositions,
                canvasPositionGenerationsRef.current,
                commitGenerations,
              ),
            );
          }
          console.error('Canvas position persistence failed', error);
        });
    },
    [canvasHistoryRef, canvasPositionGenerationsRef],
  );

  const playCanvasHistory = useCallback(
    (
      rootId: string,
      positions: ReadonlyArray<{
        readonly locationKey: string;
        readonly rect: CanvasRect;
      }>,
    ) => {
      if (positions.length === 0) return;
      canvasHistoryPlaybackRef.current = true;
      handleCanvasPositionChange({ rootId, positions }, positions[0]?.locationKey ?? '', []);
      canvasHistoryPlaybackRef.current = false;
    },
    [handleCanvasPositionChange],
  );

  const handleUndoCanvas = useCallback(() => {
    const rootId = useLibraryStore.getState().rootId;
    if (!rootId) return;
    const entry = canvasHistoryRef.current.undo();
    if (!entry || entry.rootId !== rootId) {
      if (entry) canvasHistoryRef.current.redo();
      return;
    }
    playCanvasHistory(rootId, historyPositionsForUndo(entry));
  }, [canvasHistoryRef, playCanvasHistory]);

  const handleRedoCanvas = useCallback(() => {
    const rootId = useLibraryStore.getState().rootId;
    if (!rootId) return;
    const entry = canvasHistoryRef.current.redo();
    if (!entry || entry.rootId !== rootId) {
      if (entry) canvasHistoryRef.current.undo();
      return;
    }
    playCanvasHistory(rootId, historyPositionsForRedo(entry));
  }, [canvasHistoryRef, playCanvasHistory]);
  useEffect(() => {
    const bridge = window.infiniteViewerE2E;
    if (!bridge) return undefined;
    bridge.registerCanvasHistory({
      undo: handleUndoCanvas,
      redo: handleRedoCanvas,
      applyNativeCommit: (commit) => {
        const state = useLibraryStore.getState();
        const rootId = state.rootId;
        if (!rootId) return;
        const assetsByLocation = new Map(state.assets.map((asset) => [asset.locationKey, asset] as const));
        handleCanvasPositionChange(
          {
            rootId,
            positions: commit.positions.map((position) => ({
              locationKey: position.itemId,
              rect: position.rect,
            })),
          },
          commit.anchorItemId,
          commit.positions.map((position) => ({
            locationKey: position.itemId,
            rect: position.previousRect ?? assetsByLocation.get(position.itemId)?.canvasRect ?? null,
          })),
        );
      },
    });
    return () => {
      window.infiniteViewerE2E?.registerCanvasHistory(null);
    };
  }, [handleCanvasPositionChange, handleRedoCanvas, handleUndoCanvas]);

  useApplicationShortcuts({
    commandPaletteOpen: palette.open,
    preferencesOpen: stores.preferencesOpen,
    cropDraftActive: geometry.draft !== null,
    layoutMode: stores.layoutMode,
    focusSession: stores.focusSession,
    focusInspect: stores.focusInspect,
    renameActive: rename.session !== null,
    selectedLocationKey: stores.selectedLocationKey,
    selectedAssetCount: selection.selectedAssets.length,
    shortcutBindings: stores.shortcutBindings,
    onSetCommandPaletteOpen: palette.setOpen,
    onSetPreferencesOpen: handlePreferencesOpenChange,
    onToggleDiagnosticConsole: stores.toggleDiagnosticConsole,
    onDiscardCrop: geometry.discardCrop,
    onEnterCompare: stores.enterCompare,
    onExitCompare: stores.exitCompare,
    onEnterFocus: stores.enterFocus,
    onEnterPreview: enterPreview,
    onExitFocus: stores.exitFocus,
    onSetFocusInspect: handleFocusInspect,
    onApplyCrop: geometry.applyCrop,
    onRotate: geometry.rotate,
    onClassificationChange: classification.change,
    onSelectAll: stores.selectAllAssets,
    onNavigateFocus: navigateActive,
    onNavigateFocusBoundary: navigateActiveBoundary,
    onMoveSelection: stores.moveSelection,
    onMoveSelectionToBoundary: stores.moveSelectionToBoundary,
    onNavigateGrid: gridNavigation.navigate,
    onRevealSelection: handleRevealSelectionFromShortcut,
    onZoom: handleZoom,
    onResetCamera: handleResetCamera,
    onUndoCanvas: handleUndoCanvas,
    onRedoCanvas: handleRedoCanvas,
    onToggleNativeFullscreen: photoFiles.onToggleNativeFullscreen,
    onRevealInFileManager: photoFiles.onRevealInFileManager,
    onCopySelectionPath: photoFiles.onCopySelectionPath,
    onMoveToTrash: photoFiles.onMoveToTrash,
    onUndoTrash: photoFiles.onUndoTrash,
    onToggleInspector: stores.toggleInspector,
    slideshowPlaying: stores.slideshowPlaying,
    onToggleSlideshow: stores.toggleSlideshow,
    shortcutHelpOpen: stores.shortcutHelpOpen,
    onToggleShortcutHelp: stores.toggleShortcutHelp,
  });

  useMediaPreviewPipeline({
    assets: stores.assets,
    layoutMode: stores.layoutMode,
    inspectActual: stores.focusInspect === 'actual',
    fitMarginCss,
    prefetchDirection: photoPrefetchDirection,
    activeItemId: stores.selectedLocationKey,
    selectedItemIds: stores.selectedLocationKeys,
    rendererGeneration: rendererState.rendererGeneration,
    onViewportSync: handleRendererStateChange,
  });
  useDisplayedPreviewDiagnostics(stores.diagnosticConsoleOpen);

  useBrowsePageWindow({
    rootId: viewerActive ? null : stores.rootId,
    total: stores.libraryTotal,
    layoutMode: stores.layoutMode,
    loadedOffset: stores.browseWindowOffset,
    loadedLimit: stores.browseWindowLimit,
    catalogRevision: stores.catalogRevision,
    filter: browse.filter,
    collectionId: collections.activeCollectionId,
    sort: browseSort,
    folderPrefix,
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
    gridTargetHeight: stores.gridTargetHeight,
    keepView: stores.keepView,
    wrapFolder: stores.wrapFolder,
    slideshowIntervalMs: stores.slideshowIntervalMs,
    slideshowShuffle: stores.slideshowShuffle,
    photoCounterVisible: stores.photoCounterVisible,
    photoFilmstripVisible: stores.photoFilmstripVisible,
    photoBackground: stores.photoBackground,
    fitUpscaleSmall: stores.fitUpscaleSmall,
    previewCacheBudgetMib: stores.previewCacheBudgetMib,
    shortcutBindings: stores.shortcutBindings,
    browseSortByRoot: stores.browseSortByRoot,
  };

  return (
    <ApplicationFrame
      layoutMode={stores.layoutMode}
      interfaceMode={stores.interfaceMode}
      theme={stores.theme}
      themeStyle={stores.themeStyle}
      fontFamily={stores.fontFamily}
      fontScale={stores.fontScale}
      toolbarVisible={stores.toolbarVisible && !stores.inspectImmersive}
      statusBarVisible={stores.statusBarVisible && !stores.inspectImmersive}
      diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
      focusSession={stores.focusSession}
      focusInspect={stores.focusInspect}
      inspectImmersive={stores.inspectImmersive}
      photoBackground={stores.photoBackground}
    >
      <ApplicationToolbar
        visible={stores.toolbarVisible && !stores.inspectImmersive}
        layoutMode={stores.layoutMode}
        interfaceMode={stores.interfaceMode}
        theme={stores.theme}
        selectedLocationKey={stores.selectedLocationKey}
        selectedLocationCount={stores.selectedLocationKeys.length}
        activePosition={activePosition}
        activeTotal={activeTotal}
        canPrevious={navigateAvailability.canPrevious}
        canNext={navigateAvailability.canNext}
        navigationScope={comparisonInspectionActive ? 'selection' : 'library'}
        libraryStatus={stores.libraryStatus}
        renameActive={rename.session !== null}
        commandPaletteOpen={palette.open}
        preferencesOpen={stores.preferencesOpen}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        zoomControlsVisible={stores.zoomControlsVisible}
        gridTargetHeight={stores.gridTargetHeight}
        onNavigateFocus={navigateActive}
        onSelectLayout={stores.setLayoutMode}
        onEnterCompare={stores.enterCompare}
        onExitCompare={stores.exitCompare}
        onEnterFocus={stores.enterFocus}
        onExitFocus={stores.exitFocus}
        onOpenFolder={() => void intake.openFolder()}
        onOpenImage={() => void viewer.openImage()}
        onOpenCommandPalette={() => palette.setOpen(true)}
        onOpenPreferences={() => handlePreferencesOpenChange(true)}
        onResetCamera={handleResetCamera}
        onSetTheme={stores.setTheme}
        onToggleSidebar={stores.toggleSidebar}
        onToggleInspector={stores.toggleInspector}
        onToggleInterfaceMode={stores.toggleInterfaceMode}
        onZoom={handleZoom}
        focusInspect={stores.focusInspect}
        onFocusFit={() => handleFocusInspect('fit')}
        onFocusActualSize={() => handleFocusInspect('actual')}
      />

      <ApplicationWorkspace
        interfaceMode={stores.interfaceMode}
        sidebarVisible={stores.sidebarVisible && !stores.inspectImmersive}
        inspectorVisible={stores.inspectorVisible && !stores.inspectImmersive}
        spatialDockVisible={stores.spatialDockVisible || stores.inspectImmersive}
        inspectImmersive={stores.inspectImmersive}
        sidebar={
          <LibrarySidebar
            visible={stores.sidebarVisible && !stores.inspectImmersive}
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
            sort={browseSort}
            setSort={setBrowseSort}
            folders={browseFolders.folders}
            folderPrefix={folderPrefix}
            onSelectFolder={browseFolders.select}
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
            catalogContext={catalogContext}
            layoutMode={stores.layoutMode}
            theme={stores.theme}
            photoBackground={stores.photoBackground}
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
            focusInspect={stores.focusInspect}
            onFocusInspect={handleFocusInspect}
            onOpenFolder={() => void intake.openFolder()}
            onOpenImage={() => void viewer.openImage()}
            onOpenSamples={() => void intake.openSamples()}
            catalogTotal={stores.catalogTotal}
            collectionId={collections.activeCollectionId}
            collectionName={collections.activeCollection?.name ?? null}
            filter={browse.filter}
            onClearFilters={browse.reset}
            onShowAllImages={() => collections.select(null)}
            dropHover={intake.dropHover}
            canPrevious={navigateAvailability.canPrevious}
            canNext={navigateAvailability.canNext}
            navigatePreviousLabel={navigatePreviousLabel}
            navigateNextLabel={navigateNextLabel}
            onNavigateFocus={(delta) => navigateActive(delta)}
            photoCounter={photoCounter}
            photoFilmstripVisible={stores.photoFilmstripVisible}
            onCropPreviewChange={geometry.updateCropPreview}
            onCanvasPositionChange={handleCanvasPositionChange}
            onCanvasSelectionSet={stores.selectLocationSet}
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
            canPrevious={navigateAvailability.canPrevious}
            canNext={navigateAvailability.canNext}
            navigationScope={comparisonInspectionActive ? 'selection' : 'library'}
            commandPaletteOpen={palette.open}
            preferencesOpen={stores.preferencesOpen}
            zoomControlsVisible={stores.zoomControlsVisible}
            gridTargetHeight={stores.gridTargetHeight}
            onNavigateFocus={navigateActive}
            onSelectLayout={stores.setLayoutMode}
            onEnterCompare={stores.enterCompare}
            onExitCompare={stores.exitCompare}
            onEnterFocus={stores.enterFocus}
            onExitFocus={stores.exitFocus}
            onOpenCommandPalette={() => palette.setOpen(true)}
            onOpenPreferences={() => handlePreferencesOpenChange(true)}
            onResetCamera={handleResetCamera}
            onRevealSelection={handleRevealSelectionFromShortcut}
            onZoom={handleZoom}
            focusInspect={stores.focusInspect}
            onFocusFit={() => handleFocusInspect('fit')}
            onFocusActualSize={() => handleFocusInspect('actual')}
          />
        }
        inspector={
          <ApplicationInspector
            visible={stores.inspectorVisible && !stores.inspectImmersive}
            editingControlsVisible={stores.editingControlsVisible}
            rotationControlsVisible={stores.rotationControlsVisible}
            favoritesVisible={stores.favoritesVisible}
            rootId={stores.rootId}
            layoutMode={stores.layoutMode}
            renameSession={rename.session}
            latestRenameOperation={rename.latestOperation}
            inspectInfo={inspectInfo}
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
        shortcutHelpOpen={stores.shortcutHelpOpen}
        shortcutBindings={stores.shortcutBindings}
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
        onShortcutHelpOpenChange={stores.setShortcutHelpOpen}
        onUpdatePreferences={stores.updatePreferences}
        onSetShortcut={stores.setShortcutBinding}
        onApplyChromePreset={handleChromePreset}
        onResetPreferences={stores.resetPreferences}
      />

      <ApplicationContextStatus
        statusBarVisible={stores.statusBarVisible && !stores.inspectImmersive}
        libraryStatus={stores.libraryStatus}
        scanProgress={stores.scanProgress}
        scanSummary={stores.scanSummary}
        libraryError={stores.libraryError}
        focusNavigationError={focusNavigation.error}
        mediaWorkerFailure={stores.mediaWorkerFailure}
        onCancelLibraryScan={scan.cancelLibraryScan}
        onRetryFailedPreviews={stores.retryFailedPreviews}
      />
      <ApplicationStatusBar
        visible={stores.statusBarVisible}
        preferencesOpen={stores.preferencesOpen}
        diagnosticConsoleOpen={stores.diagnosticConsoleOpen}
        diagnosticErrorCount={diagnostics.errorCount}
        sidebarVisible={stores.sidebarVisible}
        inspectorVisible={stores.inspectorVisible}
        scanIssueCount={stores.scanIssues.length}
        mediaWorkerStatus={stores.mediaWorkerStatus}
        libraryTotal={stores.libraryTotal}
        rendererState={rendererState}
        onToggleDiagnosticConsole={stores.toggleDiagnosticConsole}
        onToggleSidebar={stores.toggleSidebar}
        onToggleInspector={stores.toggleInspector}
        onOpenPreferences={() => handlePreferencesOpenChange(true)}
        onRestartMediaWorker={() => void palette.restartWorker()}
      />
    </ApplicationFrame>
  );
}
