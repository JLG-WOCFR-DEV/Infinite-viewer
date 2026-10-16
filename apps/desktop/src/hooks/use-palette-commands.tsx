import type { LayoutMode, RotationDirection, ThemeMode } from '@infinite-viewer/contracts';
import {
  AppWindow,
  CircleHelp,
  ClipboardCopy,
  Columns2,
  Columns3,
  Expand,
  ExternalLink,
  FilePenLine,
  FolderOpen,
  FolderSearch,
  Grid3X3,
  Image,
  Maximize2,
  Minimize2,
  Moon,
  Pause,
  Play,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  PanelsTopLeft,
  RefreshCcw,
  RotateCcw,
  RotateCw,
  Rows3,
  Scaling,
  Scan,
  Square,
  Sun,
  Terminal,
  Trash2,
  Undo2,
} from 'lucide-react';
import { useMemo } from 'react';

import {
  isPaletteCommandAvailable,
  paletteShortcutMeta,
  visiblePaletteCommands,
  type PaletteCommand,
} from '../components/command-palette-model';
import type { ShortcutBindings } from '../shortcut-bindings';
import { PHOTO_BACKGROUND_LABELS, type PhotoBackground } from '../photo-background-model';
import { photoNeighbourToggleLabel } from '../photo-filmstrip-model';
import type { InterfaceMode } from '../stores/use-ui-store';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;
type PaletteActionResult = void | Promise<unknown>;

export interface UsePaletteCommandsOptions {
  readonly query: string;
  readonly layoutMode: LayoutMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly slideshowPlaying: boolean;
  readonly photoZen: boolean;
  readonly photoFilmstripVisible: boolean;
  readonly photoBackground: PhotoBackground;
  readonly diagnosticConsoleOpen: boolean;
  readonly nativeFullscreen: boolean;
  readonly renameActive: boolean;
  readonly rootAvailable: boolean;
  readonly selectedCount: number;
  readonly shortcutBindings: ShortcutBindings;
  readonly onOpenFolder: () => PaletteActionResult;
  readonly onOpenImage: () => PaletteActionResult;
  readonly onOpenSamples: () => PaletteActionResult;
  readonly onRestartMediaWorker: () => PaletteActionResult;
  readonly onSetLayoutMode: (layoutMode: BrowseLayoutMode) => void;
  readonly onSetInterfaceMode: (interfaceMode: InterfaceMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onSelectAll: () => void;
  readonly onOpenRename: () => void;
  readonly onResetCamera: () => PaletteActionResult;
  readonly onFocusActualSize: () => void;
  readonly onFocusFill: () => void;
  readonly onStartCrop: () => void;
  readonly onTogglePhotoZen: () => void;
  readonly onRotate: (direction: RotationDirection) => PaletteActionResult;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onToggleSidebar: () => void;
  readonly onToggleInspector: () => void;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onToggleNativeFullscreen: () => PaletteActionResult;
  readonly onRevealInFileManager: () => PaletteActionResult;
  readonly onCopySelectionPath: () => PaletteActionResult;
  readonly onOpenDefault: () => PaletteActionResult;
  readonly onOpenWith: () => PaletteActionResult;
  readonly onMoveToTrash: () => PaletteActionResult;
  readonly onUndoTrash: () => PaletteActionResult;
  readonly onOpenTrashHistory?: (() => void) | undefined;
  readonly onToggleSlideshow: () => void;
  readonly onToggleShortcutHelp: () => void;
  readonly onTogglePhotoFilmstrip: () => void;
  readonly onCyclePhotoBackground: () => void;
}

export function usePaletteCommands({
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
  rootAvailable,
  selectedCount,
  shortcutBindings,
  onOpenFolder,
  onOpenImage,
  onOpenSamples,
  onRestartMediaWorker,
  onSetLayoutMode,
  onSetInterfaceMode,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onSelectAll,
  onOpenRename,
  onResetCamera,
  onFocusActualSize,
  onFocusFill,
  onStartCrop,
  onTogglePhotoZen,
  onRotate,
  onSetCrop,
  onToggleSidebar,
  onToggleInspector,
  onSetTheme,
  onToggleDiagnosticConsole,
  onToggleNativeFullscreen,
  onRevealInFileManager,
  onCopySelectionPath,
  onOpenDefault,
  onOpenWith,
  onMoveToTrash,
  onUndoTrash,
  onOpenTrashHistory,
  onToggleSlideshow,
  onToggleShortcutHelp,
  onTogglePhotoFilmstrip,
  onCyclePhotoBackground,
}: UsePaletteCommandsOptions): ReadonlyArray<PaletteCommand> {
  const commands = useMemo<ReadonlyArray<PaletteCommand>>(() => {
    const macPlatform = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);
    const availability = { selectedCount, rootAvailable, renameActive, layoutMode };
    return [
      {
        id: 'open-image',
        label: 'Ouvrir une image',
        group: 'Bibliothèque',
        meta: paletteShortcutMeta('open-image', shortcutBindings, macPlatform),
        icon: <Image size={15} />,
        disabled: !isPaletteCommandAvailable('open-image', availability),
        run: () => void onOpenImage(),
      },
      {
        id: 'open-folder',
        label: 'Ajouter un dossier',
        group: 'Bibliothèque',
        meta: paletteShortcutMeta('open-folder', shortcutBindings, macPlatform),
        icon: <FolderOpen size={15} />,
        disabled: !isPaletteCommandAvailable('open-folder', availability),
        run: () => void onOpenFolder(),
      },
      {
        id: 'open-samples',
        label: 'Ouvrir les images d’exemple',
        group: 'Bibliothèque',
        meta: '',
        icon: <Image size={15} />,
        disabled: !isPaletteCommandAvailable('open-samples', availability),
        run: () => void onOpenSamples(),
      },
      {
        id: 'restart-media-worker',
        label: 'Relancer le décodage des aperçus',
        group: 'Avancé',
        meta: '',
        icon: <RefreshCcw size={15} />,
        run: () => void onRestartMediaWorker(),
      },
      {
        id: 'grid',
        label: 'Passer en grille',
        group: 'Disposition',
        meta: '',
        icon: <Grid3X3 size={15} />,
        run: () => onSetLayoutMode('grid'),
      },
      {
        id: 'canvas',
        label: 'Passer en Canvas',
        group: 'Disposition',
        meta: '',
        icon: <Columns3 size={15} />,
        run: () => onSetLayoutMode('canvas'),
      },
      {
        id: layoutMode === 'compare' ? 'leave-compare' : 'compare',
        label:
          layoutMode === 'compare'
            ? 'Quitter la comparaison'
            : selectedCount < 2
              ? 'Comparer — sélectionnez 2 à 6 images'
              : selectedCount > 6
                ? `Comparer — maximum 6 images (${selectedCount.toLocaleString('fr-FR')} sélectionnées)`
                : `Comparer ${selectedCount.toLocaleString('fr-FR')} images`,
        group: 'Disposition',
        meta: paletteShortcutMeta(
          layoutMode === 'compare' ? 'leave-compare' : 'compare',
          shortcutBindings,
          macPlatform,
        ),
        icon: <Columns2 size={15} />,
        disabled: !isPaletteCommandAvailable(
          layoutMode === 'compare' ? 'leave-compare' : 'compare',
          availability,
        ),
        run: layoutMode === 'compare' ? onExitCompare : onEnterCompare,
      },
      {
        id: layoutMode === 'focus' ? 'leave-focus' : 'focus',
        label: layoutMode === 'focus' ? 'Quitter Photo' : 'Ouvrir la sélection en Photo',
        group: 'Disposition',
        meta: paletteShortcutMeta(
          layoutMode === 'focus' ? 'leave-focus' : 'focus',
          shortcutBindings,
          macPlatform,
        ),
        icon: layoutMode === 'focus' ? <Minimize2 size={15} /> : <Maximize2 size={15} />,
        disabled: !isPaletteCommandAvailable(layoutMode === 'focus' ? 'leave-focus' : 'focus', availability),
        run: layoutMode === 'focus' ? onExitFocus : onEnterFocus,
      },
      {
        id: 'select-all',
        label:
          layoutMode === 'compare'
            ? 'Sélectionner tout — quittez la comparaison'
            : 'Sélectionner toutes les images chargées',
        group: 'Sélection',
        meta: paletteShortcutMeta('select-all', shortcutBindings, macPlatform),
        icon: <Grid3X3 size={15} />,
        disabled: !isPaletteCommandAvailable('select-all', availability),
        run: onSelectAll,
      },
      {
        id: 'rename-selection',
        label: 'Renommer la sélection',
        group: 'Sélection',
        meta: paletteShortcutMeta('rename-selection', shortcutBindings, macPlatform),
        icon: <FilePenLine size={15} />,
        disabled: !isPaletteCommandAvailable('rename-selection', availability),
        run: onOpenRename,
      },
      {
        id: 'reveal-in-file-manager',
        label: macPlatform ? 'Révéler dans le Finder' : 'Révéler dans l’explorateur de fichiers',
        group: 'Sélection',
        meta: paletteShortcutMeta('reveal-in-file-manager', shortcutBindings, macPlatform),
        icon: <FolderSearch size={15} />,
        disabled: !isPaletteCommandAvailable('reveal-in-file-manager', availability),
        run: () => void onRevealInFileManager(),
      },
      {
        id: 'open-default',
        label: 'Ouvrir',
        group: 'Sélection',
        meta: '',
        icon: <ExternalLink size={15} />,
        disabled: !isPaletteCommandAvailable('open-default', availability),
        run: () => void onOpenDefault(),
      },
      {
        id: 'open-with',
        label: 'Ouvrir avec…',
        group: 'Sélection',
        meta: '',
        icon: <AppWindow size={15} />,
        disabled: !isPaletteCommandAvailable('open-with', availability),
        run: () => void onOpenWith(),
      },
      {
        id: 'copy-selection-path',
        label: 'Copier le chemin du fichier',
        group: 'Sélection',
        meta: paletteShortcutMeta('copy-selection-path', shortcutBindings, macPlatform),
        icon: <ClipboardCopy size={15} />,
        disabled: !isPaletteCommandAvailable('copy-selection-path', availability),
        run: () => void onCopySelectionPath(),
      },
      {
        id: 'move-to-trash',
        label: 'Mettre à la corbeille',
        group: 'Sélection',
        meta: paletteShortcutMeta('move-to-trash', shortcutBindings, macPlatform),
        icon: <Trash2 size={15} />,
        disabled: !isPaletteCommandAvailable('move-to-trash', availability),
        run: () => void onMoveToTrash(),
      },
      {
        id: 'undo-trash',
        label: 'Annuler la mise à la corbeille',
        group: 'Sélection',
        meta: paletteShortcutMeta('undo-trash', shortcutBindings, macPlatform),
        icon: <Undo2 size={15} />,
        run: () => void onUndoTrash(),
      },
      {
        id: 'trash-history',
        label: 'Historique de corbeille',
        group: 'Bibliothèque',
        meta: '',
        icon: <Trash2 size={15} />,
        disabled: !onOpenTrashHistory,
        run: () => onOpenTrashHistory?.(),
      },
      {
        id: 'toggle-fullscreen',
        label: nativeFullscreen ? 'Quitter le plein écran' : 'Plein écran',
        group: 'Interface',
        meta: paletteShortcutMeta('toggle-fullscreen', shortcutBindings, macPlatform),
        icon: <Expand size={15} />,
        run: () => void onToggleNativeFullscreen(),
      },
      {
        id: 'reset-camera',
        label: layoutMode === 'focus' ? 'Ajuster l’image à la fenêtre' : 'Réinitialiser la caméra',
        group: 'Viewport',
        meta: paletteShortcutMeta('reset-camera', shortcutBindings, macPlatform),
        icon: <Scan size={15} />,
        run: () => void onResetCamera(),
      },
      {
        id: 'focus-actual-size',
        label: 'Afficher l’image à 100 %',
        group: 'Viewport',
        meta: paletteShortcutMeta('focus-actual-size', shortcutBindings, macPlatform),
        icon: <Scaling size={15} />,
        disabled: !isPaletteCommandAvailable('focus-actual-size', availability),
        run: onFocusActualSize,
      },
      {
        id: 'focus-fill',
        label: 'Remplir la fenêtre avec l’image',
        group: 'Viewport',
        meta: paletteShortcutMeta('focus-fill', shortcutBindings, macPlatform),
        icon: <Expand size={15} />,
        disabled: layoutMode !== 'focus',
        run: onFocusFill,
      },
      {
        id: 'photo-zen',
        label: photoZen ? 'Restaurer l’interface Photo' : 'Afficher la photo seule',
        group: 'Interface',
        meta: paletteShortcutMeta('photo-zen', shortcutBindings, macPlatform),
        icon: <Square size={15} />,
        disabled: layoutMode !== 'focus',
        run: onTogglePhotoZen,
      },
      {
        id: 'slideshow',
        label: slideshowPlaying ? 'Arrêter le diaporama' : 'Lancer le diaporama',
        group: 'Viewport',
        meta: paletteShortcutMeta('slideshow', shortcutBindings, macPlatform),
        icon: slideshowPlaying ? <Pause size={15} /> : <Play size={15} />,
        disabled: !isPaletteCommandAvailable('slideshow', availability),
        run: onToggleSlideshow,
      },
      {
        id: 'rotate-clockwise',
        label: 'Tourner l’image à droite',
        group: 'Géométrie',
        meta: paletteShortcutMeta('rotate-clockwise', shortcutBindings, macPlatform),
        icon: <RotateCw size={15} />,
        disabled: !isPaletteCommandAvailable('rotate-clockwise', availability),
        run: () => void onRotate('clockwise'),
      },
      {
        id: 'rotate-counterclockwise',
        label: 'Tourner l’image à gauche',
        group: 'Géométrie',
        meta: paletteShortcutMeta('rotate-counterclockwise', shortcutBindings, macPlatform),
        icon: <RotateCcw size={15} />,
        disabled: !isPaletteCommandAvailable('rotate-counterclockwise', availability),
        run: () => void onRotate('counterclockwise'),
      },
      {
        id: 'crop-free',
        label: 'Recadrer l’image librement',
        group: 'Géométrie',
        meta: paletteShortcutMeta('crop-free', shortcutBindings, macPlatform),
        icon: <Grid3X3 size={15} />,
        disabled: selectedCount <= 0,
        run: onStartCrop,
      },
      {
        id: 'crop-original',
        label: 'Réinitialiser le recadrage',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
        disabled: !isPaletteCommandAvailable('crop-original', availability),
        run: () => onSetCrop(null),
      },
      {
        id: 'crop-square',
        label: 'Recadrer au format carré',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
        disabled: !isPaletteCommandAvailable('crop-square', availability),
        run: () => onSetCrop(1),
      },
      {
        id: 'interface-mode',
        label: interfaceMode === 'spatial' ? 'Utiliser l’interface galerie' : 'Utiliser l’interface spatiale',
        group: 'Interface',
        meta: '',
        icon: <PanelsTopLeft size={15} />,
        run: () => onSetInterfaceMode(interfaceMode === 'spatial' ? 'gallery' : 'spatial'),
      },
      {
        id: 'sidebar',
        label: sidebarVisible ? 'Masquer la barre latérale' : 'Afficher la barre latérale',
        group: 'Interface',
        meta: '',
        icon: sidebarVisible ? <PanelLeftClose size={15} /> : <PanelLeftOpen size={15} />,
        run: onToggleSidebar,
      },
      {
        id: 'inspector',
        label: inspectorVisible ? 'Masquer l’inspecteur' : 'Afficher l’inspecteur',
        group: 'Interface',
        meta: paletteShortcutMeta('inspector', shortcutBindings, macPlatform),
        icon: inspectorVisible ? <PanelRightClose size={15} /> : <PanelRightOpen size={15} />,
        run: onToggleInspector,
      },
      {
        id: 'theme',
        label: theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre',
        group: 'Interface',
        meta: '',
        icon: theme === 'dark' ? <Sun size={15} /> : <Moon size={15} />,
        run: () => onSetTheme(theme === 'dark' ? 'light' : 'dark'),
      },
      {
        id: 'shortcut-help',
        label: 'Aide des raccourcis',
        group: 'Interface',
        meta: paletteShortcutMeta('shortcut-help', shortcutBindings, macPlatform),
        icon: <CircleHelp size={15} />,
        run: onToggleShortcutHelp,
      },
      {
        id: 'photo-filmstrip',
        label: photoNeighbourToggleLabel(photoFilmstripVisible),
        group: 'Interface',
        meta: paletteShortcutMeta('photo-filmstrip', shortcutBindings, macPlatform),
        icon: <Rows3 size={15} />,
        run: onTogglePhotoFilmstrip,
      },
      {
        id: 'photo-background',
        label: `Fond Photo : ${PHOTO_BACKGROUND_LABELS[photoBackground]}`,
        group: 'Interface',
        meta: paletteShortcutMeta('photo-background', shortcutBindings, macPlatform),
        icon: <Square size={15} />,
        run: onCyclePhotoBackground,
      },
      {
        id: 'diagnostic-console',
        label: diagnosticConsoleOpen
          ? 'Masquer le journal de diagnostic'
          : 'Afficher le journal de diagnostic',
        group: 'Avancé',
        meta: paletteShortcutMeta('diagnostic-console', shortcutBindings, macPlatform),
        icon: <Terminal size={15} />,
        run: onToggleDiagnosticConsole,
      },
    ];
  }, [
    diagnosticConsoleOpen,
    inspectorVisible,
    nativeFullscreen,
    interfaceMode,
    layoutMode,
    onEnterCompare,
    onEnterFocus,
    onExitCompare,
    onExitFocus,
    onFocusActualSize,
    onFocusFill,
    onStartCrop,
    onTogglePhotoZen,
    photoZen,
    onOpenFolder,
    onOpenImage,
    onOpenRename,
    onOpenSamples,
    onResetCamera,
    onRestartMediaWorker,
    onRotate,
    onSelectAll,
    onSetCrop,
    onSetLayoutMode,
    onSetInterfaceMode,
    onSetTheme,
    onToggleDiagnosticConsole,
    onToggleInspector,
    onToggleNativeFullscreen,
    onRevealInFileManager,
    onCopySelectionPath,
    onOpenDefault,
    onOpenWith,
    onMoveToTrash,
    onUndoTrash,
    onOpenTrashHistory,
    onToggleSlideshow,
    onToggleShortcutHelp,
    onTogglePhotoFilmstrip,
    onCyclePhotoBackground,
    onToggleSidebar,
    photoBackground,
    photoFilmstripVisible,
    slideshowPlaying,
    renameActive,
    rootAvailable,
    selectedCount,
    shortcutBindings,
    sidebarVisible,
    theme,
  ]);

  return useMemo(
    () => visiblePaletteCommands(commands, query, { rootAvailable, layoutMode }),
    [commands, layoutMode, query, rootAvailable],
  );
}
