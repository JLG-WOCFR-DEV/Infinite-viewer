import type { BrowseAsset, BrowsePage, RotationDirection } from '@infinite-viewer/contracts';
import { useCallback, useState } from 'react';

import type { PaletteCommand } from '../components/command-palette-model';
import { nextPhotoBackground } from '../photo-background-model';
import { restartMediaWorker } from '../services/media-worker-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';
import { useUiStore } from '../stores/use-ui-store';
import { useLibrarySearch, type LibrarySearchState } from './use-library-search';
import { usePaletteCommands } from './use-palette-commands';

type PaletteActionResult = void | Promise<unknown>;

export interface UseApplicationCommandPaletteOptions {
  readonly renameActive: boolean;
  readonly selectedCount: number;
  readonly onOpenFolder: () => PaletteActionResult;
  readonly onOpenImage: () => PaletteActionResult;
  readonly onOpenSamples: () => PaletteActionResult;
  readonly onOpenRename: () => void;
  readonly onRotate: (direction: RotationDirection) => PaletteActionResult;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onResetCamera: () => PaletteActionResult;
  readonly onFocusInspect: (mode: 'fit' | 'actual') => void;
  readonly onToggleNativeFullscreen: () => PaletteActionResult;
  readonly onRevealInFileManager: () => PaletteActionResult;
  readonly onCopySelectionPath: () => PaletteActionResult;
  readonly onOpenDefault: () => PaletteActionResult;
  readonly onOpenWith: () => PaletteActionResult;
  readonly onMoveToTrash: () => PaletteActionResult;
  readonly onUndoTrash: () => PaletteActionResult;
  readonly onToggleShortcutHelp: () => void;
}

export interface ApplicationCommandPaletteState {
  readonly open: boolean;
  readonly query: string;
  readonly search: LibrarySearchState;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly setQuery: (query: string) => void;
  readonly setOpen: (open: boolean) => void;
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

export function runEnabledPaletteCommand(command: PaletteCommand, onComplete: () => void): boolean {
  if (command.disabled) return false;
  command.run();
  onComplete();
  return true;
}

export function useApplicationCommandPalette({
  renameActive,
  selectedCount,
  onOpenFolder,
  onOpenImage,
  onOpenSamples,
  onOpenRename,
  onRotate,
  onSetCrop,
  onResetCamera,
  onFocusInspect,
  onToggleNativeFullscreen,
  onRevealInFileManager,
  onCopySelectionPath,
  onOpenDefault,
  onOpenWith,
  onMoveToTrash,
  onUndoTrash,
  onToggleShortcutHelp,
}: UseApplicationCommandPaletteOptions): ApplicationCommandPaletteState {
  const open = useUiStore((state) => state.commandPaletteOpen);
  const layoutMode = useUiStore((state) => state.layoutMode);
  const interfaceMode = useUiStore((state) => state.interfaceMode);
  const theme = useUiStore((state) => state.theme);
  const sidebarVisible = useUiStore((state) => state.sidebarVisible);
  const inspectorVisible = useUiStore((state) => state.inspectorVisible);
  const diagnosticConsoleOpen = useUiStore((state) => state.diagnosticConsoleOpen);
  const setOpen = useUiStore((state) => state.setCommandPaletteOpen);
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
  const toggleSlideshow = useUiStore((state) => state.toggleSlideshow);
  const photoFilmstripVisible = useUiStore((state) => state.photoFilmstripVisible);
  const photoBackground = useUiStore((state) => state.photoBackground);
  const updatePreferences = useUiStore((state) => state.updatePreferences);
  const toggleDiagnosticConsole = useUiStore((state) => state.toggleDiagnosticConsole);
  const nativeFullscreen = useUiStore((state) => state.nativeFullscreen);
  const shortcutBindings = useUiStore((state) => state.shortcutBindings);
  const rootId = useLibraryStore((state) => state.rootId);
  const total = useLibraryStore((state) => state.total);
  const catalogRevision = useLibraryStore((state) => state.catalogRevision);
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const selectAll = useLibraryStore((state) => state.selectAll);
  const setMediaWorkerStatus = useMediaWorkerStore((state) => state.setStatus);
  const retryFailedPreviews = useMediaWorkerStore((state) => state.retryFailedPreviews);
  const [query, setQuery] = useState('');
  const search = useLibrarySearch(open, rootId, query, catalogRevision);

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
    photoFilmstripVisible,
    photoBackground,
    diagnosticConsoleOpen,
    nativeFullscreen,
    renameActive,
    rootAvailable: rootId !== null,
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
    onSelectAll: selectAll,
    onOpenRename,
    onResetCamera,
    onFocusActualSize: () => onFocusInspect('actual'),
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
    onToggleSlideshow: toggleSlideshow,
    onToggleShortcutHelp,
    onTogglePhotoFilmstrip: () => updatePreferences({ photoFilmstripVisible: !photoFilmstripVisible }),
    onCyclePhotoBackground: () =>
      updatePreferences({ photoBackground: nextPhotoBackground(photoBackground) }),
  });

  const close = useCallback(() => {
    setQuery('');
    setOpen(false);
  }, [setOpen]);
  const changeOpen = useCallback(
    (nextOpen: boolean) => {
      setOpen(nextOpen);
      if (!nextOpen) setQuery('');
    },
    [setOpen],
  );
  const runCommand = useCallback(
    (command: PaletteCommand) => {
      runEnabledPaletteCommand(command, close);
    },
    [close],
  );
  const openAsset = useCallback(
    (asset: BrowseAsset) => {
      setFocusWindow(createPaletteAssetPage(asset, total), catalogRevision);
      selectLocation(asset.locationKey, 'replace');
      enterFocus();
      close();
    },
    [catalogRevision, close, enterFocus, selectLocation, setFocusWindow, total],
  );

  return {
    open,
    query,
    search,
    commands,
    setQuery,
    setOpen,
    changeOpen,
    runCommand,
    openAsset,
    restartWorker,
  };
}
