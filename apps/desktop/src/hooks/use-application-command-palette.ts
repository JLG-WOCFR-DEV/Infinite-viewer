import type {
  BrowseAsset,
  BrowseClassificationFilter,
  BrowsePage,
  BrowseSort,
  RotationDirection,
} from '@infinite-viewer/contracts';
import { useCallback, useState, useRef } from 'react';

import type { PaletteCommand } from '../components/command-palette-model';
import { nextPhotoBackground } from '../photo-background-model';
import { restartMediaWorker } from '../services/media-worker-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';
import { useUiStore } from '../stores/use-ui-store';
import type { SourceQueryWorkspace } from '../source-query-workspace';
import type { TemporaryLibraryPhotoSession } from '../temporary-library-photo';
import {
  librarySearchRequestKey,
  effectiveLibrarySearchScope,
  searchResultIsCurrent,
  useLibrarySearch,
  type LibrarySearchScope,
  type LibrarySearchScopeKind,
  type LibrarySearchState,
} from './use-library-search';
import { usePaletteCommands } from './use-palette-commands';

type PaletteActionResult = void | Promise<unknown>;

export interface UseApplicationCommandPaletteOptions {
  readonly scope?: {
    readonly rootId: string | null;
    readonly available: boolean;
    readonly revision: number;
    readonly selectAll: () => void;
    readonly sourceQuery?: SourceQueryWorkspace;
  };
  readonly renameActive: boolean;
  readonly selectedCount: number;
  readonly onOpenFolder: () => PaletteActionResult;
  readonly onOpenImage: () => PaletteActionResult;
  readonly onOpenSamples: () => PaletteActionResult;
  readonly onOpenRename: () => void;
  readonly onRotate: (direction: RotationDirection) => PaletteActionResult;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onStartCrop: () => void;
  readonly onResetCamera: () => PaletteActionResult;
  readonly onFocusInspect: (mode: 'fit' | 'fill' | 'actual') => void;
  readonly onToggleNativeFullscreen: () => PaletteActionResult;
  readonly onRevealInFileManager: () => PaletteActionResult;
  readonly onCopySelectionPath: () => PaletteActionResult;
  readonly onOpenDefault: () => PaletteActionResult;
  readonly onOpenWith: () => PaletteActionResult;
  readonly onMoveToTrash: () => PaletteActionResult;
  readonly onUndoTrash: () => PaletteActionResult;
  readonly onOpenTrashHistory?: (() => void) | undefined;
  readonly onToggleShortcutHelp: () => void;
  readonly browseFilter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly folderPrefix: string | null;
  readonly browseSort: BrowseSort;
}

export interface ApplicationCommandPaletteState {
  readonly open: boolean;
  readonly searchOnly: boolean;
  readonly query: string;
  readonly search: LibrarySearchState;
  readonly searchScope: LibrarySearchScopeKind;
  readonly setSearchScope: (scope: LibrarySearchScopeKind) => void;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly setQuery: (query: string) => void;
  readonly setOpen: (open: boolean) => void;
  readonly openSearch: () => void;
  readonly changeOpen: (open: boolean) => void;
  readonly runCommand: (command: PaletteCommand) => void;
  readonly openAsset: (asset: BrowseAsset) => void;
  readonly restartWorker: () => Promise<void>;
}

export function createPaletteAssetPage(asset: BrowseAsset, total: number): BrowsePage {
  return {
    rootId: asset.rootId,
    offset: asset.layoutIndex,
    total,
    assets: [asset],
  };
}

export interface LibrarySearchActivation {
  readonly page: BrowsePage;
  readonly beginTemporary: boolean;
}

/** Photo total is the navigable context, never the filtered grid total. A stale hit is refused. */
export function planLibrarySearchActivation(input: {
  readonly scope: LibrarySearchScopeKind;
  readonly requestKey: string | null;
  readonly search: LibrarySearchState;
  readonly asset: BrowseAsset;
  readonly temporarySessionActive: boolean;
}): LibrarySearchActivation | null {
  if (!input.search.page || !searchResultIsCurrent(input.requestKey, input.search, input.asset)) return null;
  return {
    page: createPaletteAssetPage(input.asset, input.search.page.contextTotal),
    beginTemporary: input.scope === 'library' && !input.temporarySessionActive,
  };
}

export function runEnabledPaletteCommand(command: PaletteCommand, onComplete: () => void): boolean {
  if (command.disabled) return false;
  command.run();
  onComplete();
  return true;
}

export function useApplicationCommandPalette({
  scope,
  renameActive,
  selectedCount,
  onOpenFolder,
  onOpenImage,
  onOpenSamples,
  onOpenRename,
  onRotate,
  onSetCrop,
  onStartCrop,
  onResetCamera,
  onFocusInspect,
  onToggleNativeFullscreen,
  onRevealInFileManager,
  onCopySelectionPath,
  onOpenDefault,
  onOpenWith,
  onMoveToTrash,
  onUndoTrash,
  onOpenTrashHistory,
  onToggleShortcutHelp,
  browseFilter,
  collectionId,
  folderPrefix,
  browseSort,
}: UseApplicationCommandPaletteOptions): ApplicationCommandPaletteState {
  const open = useUiStore((state) => state.commandPaletteOpen);
  const layoutMode = useUiStore((state) => state.layoutMode);
  const interfaceMode = useUiStore((state) => state.interfaceMode);
  const theme = useUiStore((state) => state.theme);
  const sidebarVisible = useUiStore((state) => state.sidebarVisible);
  const inspectorVisible = useUiStore((state) => state.inspectorVisible);
  const diagnosticConsoleOpen = useUiStore((state) => state.diagnosticConsoleOpen);
  const setStoreOpen = useUiStore((state) => state.setCommandPaletteOpen);
  const setLayoutMode = useUiStore((state) => state.setLayoutMode);
  const setInterfaceMode = useUiStore((state) => state.setInterfaceMode);
  const enterCompare = useUiStore((state) => state.enterCompare);
  const exitCompare = useUiStore((state) => state.exitCompare);
  const enterFocus = useUiStore((state) => state.enterFocus);
  const exitFocus = useUiStore((state) => state.exitFocus);
  const setTheme = useUiStore((state) => state.setTheme);
  const toggleSidebar = useUiStore((state) => state.toggleSidebar);
  const toggleInspector = useUiStore((state) => state.toggleInspector);
  const slideshowPlaying = useUiStore((state) => state.slideshowPlaying);
  const photoZen = useUiStore((state) => state.photoZen || state.inspectImmersive);
  const togglePhotoZen = useUiStore((state) => state.togglePhotoZen);
  const toggleSlideshow = useUiStore((state) => state.toggleSlideshow);
  const photoFilmstripVisible = useUiStore((state) => state.photoFilmstripVisible);
  const photoBackground = useUiStore((state) => state.photoBackground);
  const updatePreferences = useUiStore((state) => state.updatePreferences);
  const toggleDiagnosticConsole = useUiStore((state) => state.toggleDiagnosticConsole);
  const nativeFullscreen = useUiStore((state) => state.nativeFullscreen);
  const shortcutBindings = useUiStore((state) => state.shortcutBindings);
  const libraryRootId = useLibraryStore((state) => state.rootId);
  const libraryRevision = useLibraryStore((state) => state.catalogRevision);
  const rootId = scope ? scope.rootId : libraryRootId;
  const catalogRevision = scope ? scope.revision : libraryRevision;
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const beginTemporaryLibraryPhoto = useLibraryStore((state) => state.beginTemporaryLibraryPhoto);
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const selectAll = useLibraryStore((state) => state.selectAll);
  const setMediaWorkerStatus = useMediaWorkerStore((state) => state.setStatus);
  const retryFailedPreviews = useMediaWorkerStore((state) => state.retryFailedPreviews);
  const [query, setQueryState] = useState('');
  const activationIntent = useRef(0);
  const [activationError, setActivationError] = useState<string | null>(null);
  const setQuery = useCallback((value: string) => {
    activationIntent.current += 1;
    setActivationError(null);
    setQueryState(value);
  }, []);
  const [searchOnly, setSearchOnly] = useState(false);
  const [searchScope, setSearchScopeState] = useState<LibrarySearchScopeKind>('active');
  const setSearchScope = useCallback((value: LibrarySearchScopeKind) => {
    activationIntent.current += 1;
    setActivationError(null);
    setSearchScopeState(value);
  }, []);
  const setOpen = useCallback(
    (nextOpen: boolean) => {
      activationIntent.current += 1;
      setActivationError(null);
      if (nextOpen) {
        setSearchOnly(false);
        setSearchScope('active');
      }
      setStoreOpen(nextOpen);
    },
    [setStoreOpen, setSearchScope],
  );
  const openSearch = useCallback(() => {
    setQuery('');
    setSearchOnly(true);
    setSearchScope('active');
    setStoreOpen(true);
  }, [setStoreOpen, setQuery, setSearchScope]);
  const librarySearchScope: LibrarySearchScope = {
    kind: searchScope,
    filter: browseFilter,
    collectionId,
    folderPrefix,
    sort: browseSort,
  };
  const sourceWorkspace = scope?.sourceQuery;
  const sourceContext = sourceWorkspace?.getSnapshot().context ?? null;
  const search = useLibrarySearch(open, rootId, query, catalogRevision, librarySearchScope, sourceContext);

  const restartWorker = useCallback(async () => {
    try {
      setMediaWorkerStatus(await restartMediaWorker());
      retryFailedPreviews();
    } catch (error: unknown) {
      console.error('Media worker restart failed', error);
    }
  }, [retryFailedPreviews, setMediaWorkerStatus]);

  const commands = usePaletteCommands({
    query,
    layoutMode,
    interfaceMode,
    theme,
    sidebarVisible,
    inspectorVisible,
    slideshowPlaying,
    photoZen,
    photoFilmstripVisible,
    photoBackground,
    diagnosticConsoleOpen,
    nativeFullscreen,
    renameActive,
    rootAvailable: scope ? scope.available : rootId !== null,
    selectedCount,
    shortcutBindings,
    onOpenFolder,
    onOpenImage,
    onOpenSamples,
    onRestartMediaWorker: restartWorker,
    onSetLayoutMode: setLayoutMode,
    onSetInterfaceMode: setInterfaceMode,
    onEnterCompare: enterCompare,
    onExitCompare: exitCompare,
    onEnterFocus: enterFocus,
    onExitFocus: exitFocus,
    onSelectAll: scope ? scope.selectAll : selectAll,
    onOpenRename,
    onResetCamera,
    onFocusActualSize: () => onFocusInspect('actual'),
    onFocusFill: () => onFocusInspect('fill'),
    onStartCrop,
    onTogglePhotoZen: togglePhotoZen,
    onRotate,
    onSetCrop,
    onToggleSidebar: toggleSidebar,
    onToggleInspector: toggleInspector,
    onSetTheme: setTheme,
    onToggleDiagnosticConsole: toggleDiagnosticConsole,
    onToggleNativeFullscreen,
    onRevealInFileManager,
    onCopySelectionPath,
    onOpenDefault,
    onOpenWith,
    onMoveToTrash,
    onUndoTrash,
    onOpenTrashHistory,
    onToggleSlideshow: toggleSlideshow,
    onToggleShortcutHelp,
    onTogglePhotoFilmstrip: () => updatePreferences({ photoFilmstripVisible: !photoFilmstripVisible }),
    onCyclePhotoBackground: () =>
      updatePreferences({ photoBackground: nextPhotoBackground(photoBackground) }),
  });

  const close = useCallback(() => {
    setQuery('');
    setOpen(false);
  }, [setOpen, setQuery]);
  const changeOpen = useCallback(
    (nextOpen: boolean) => {
      setOpen(nextOpen);
      if (!nextOpen) setQuery('');
    },
    [setOpen, setQuery],
  );
  const runCommand = useCallback(
    (command: PaletteCommand) => {
      runEnabledPaletteCommand(command, close);
    },
    [close],
  );
  const openAsset = useCallback(
    (asset: BrowseAsset) => {
      if (sourceWorkspace) {
        const live = sourceWorkspace.getSnapshot();
        const context = live.context;
        const key = librarySearchRequestKey(
          true,
          null,
          query,
          context?.revision ?? 0,
          {
            kind: searchScope,
            filter: browseFilter,
            collectionId: null,
            folderPrefix: null,
            sort: browseSort,
          },
          context,
        );
        if (
          !context ||
          !searchResultIsCurrent(key, search, asset) ||
          !('displayItemId' in asset) ||
          typeof asset.displayItemId !== 'string'
        )
          return;
        const request = ++activationIntent.current;
        const effective = effectiveLibrarySearchScope({
          kind: searchScope,
          filter: browseFilter,
          collectionId: null,
          folderPrefix: null,
          sort: browseSort,
        });
        void sourceWorkspace
          .activateSearchResult({
            itemId: asset.displayItemId,
            context,
            view: { filter: effective.filter, sort: effective.sort },
            wholeSources: searchScope === 'library',
            contextTotal: search.page!.contextTotal,
            isCurrent: () => request === activationIntent.current && useUiStore.getState().commandPaletteOpen,
          })
          .then((activated) => {
            if (request !== activationIntent.current) return;
            if (activated) {
              enterFocus();
              close();
            } else setActivationError('La recherche a changé. Relancez-la pour ouvrir cette image.');
          })
          .catch((cause: unknown) => {
            if (request === activationIntent.current)
              setActivationError(
                cause instanceof Error ? cause.message : 'Cette image ne peut pas être ouverte.',
              );
          });
        return;
      }
      const library = useLibraryStore.getState();
      const requestKey = librarySearchRequestKey(true, library.rootId, query, library.catalogRevision, {
        kind: searchScope,
        filter: browseFilter,
        collectionId,
        folderPrefix,
        sort: browseSort,
      });
      const activation = planLibrarySearchActivation({
        scope: searchScope,
        requestKey,
        search,
        asset,
        temporarySessionActive: library.temporaryLibraryPhoto !== null,
      });
      if (!activation) return;
      if (activation.beginTemporary) {
        const snapshot: TemporaryLibraryPhotoSession = {
          catalogRevision: library.catalogRevision,
          windowOffset: library.windowOffset,
          windowLimit: library.windowLimit,
          total: library.total,
          assets: library.assets,
          selectedLocationKey: library.selectedLocationKey,
          selectedLocationKeys: library.selectedLocationKeys,
          selectionAnchorLocationKey: library.selectionAnchorLocationKey,
          orderedLocationKeys: library.orderedLocationKeys,
          filter: browseFilter,
          collectionId,
          folderPrefix,
          sort: browseSort,
        };
        beginTemporaryLibraryPhoto(snapshot);
      }
      setFocusWindow(activation.page, library.catalogRevision);
      selectLocation(asset.locationKey, 'replace');
      enterFocus();
      close();
    },
    [
      sourceWorkspace,
      beginTemporaryLibraryPhoto,
      browseFilter,
      browseSort,
      close,
      collectionId,
      enterFocus,
      folderPrefix,
      query,
      search,
      searchScope,
      selectLocation,
      setFocusWindow,
    ],
  );

  return {
    open,
    searchOnly,
    query,
    search: activationError ? { ...search, status: 'error', error: activationError } : search,
    searchScope,
    setSearchScope,
    commands: searchOnly ? [] : commands,
    setQuery,
    setOpen,
    openSearch,
    changeOpen,
    runCommand,
    openAsset,
    restartWorker,
  };
}
