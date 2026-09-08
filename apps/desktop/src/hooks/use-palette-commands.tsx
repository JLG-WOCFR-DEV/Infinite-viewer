import type { LayoutMode, RotationDirection, ThemeMode } from '@infinite-viewer/contracts';
import {
  Columns2,
  Columns3,
  FilePenLine,
  FolderOpen,
  Grid3X3,
  Image,
  Maximize2,
  Minimize2,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  PanelsTopLeft,
  RefreshCcw,
  RotateCcw,
  RotateCw,
  Sun,
  Terminal,
} from 'lucide-react';
import { useMemo } from 'react';

import type { PaletteCommand } from '../components/command-palette-model';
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
  readonly diagnosticConsoleOpen: boolean;
  readonly renameActive: boolean;
  readonly rootAvailable: boolean;
  readonly selectedCount: number;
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
  readonly onRotate: (direction: RotationDirection) => PaletteActionResult;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onToggleSidebar: () => void;
  readonly onToggleInspector: () => void;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleDiagnosticConsole: () => void;
}

export function usePaletteCommands({
  query,
  layoutMode,
  interfaceMode,
  theme,
  sidebarVisible,
  inspectorVisible,
  diagnosticConsoleOpen,
  renameActive,
  rootAvailable,
  selectedCount,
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
  onRotate,
  onSetCrop,
  onToggleSidebar,
  onToggleInspector,
  onSetTheme,
  onToggleDiagnosticConsole,
}: UsePaletteCommandsOptions): ReadonlyArray<PaletteCommand> {
  const commands = useMemo<ReadonlyArray<PaletteCommand>>(
    () => [
      {
        id: 'open-image',
        label: 'Ouvrir une image',
        group: 'Bibliothèque',
        meta: '',
        icon: <Image size={15} />,
        disabled: renameActive,
        run: () => void onOpenImage(),
      },
      {
        id: 'open-folder',
        label: 'Ajouter un dossier',
        group: 'Bibliothèque',
        meta: '',
        icon: <FolderOpen size={15} />,
        disabled: renameActive,
        run: () => void onOpenFolder(),
      },
      {
        id: 'open-samples',
        label: 'Ouvrir les images d’exemple',
        group: 'Bibliothèque',
        meta: '',
        icon: <Image size={15} />,
        disabled: renameActive,
        run: () => void onOpenSamples(),
      },
      {
        id: 'restart-media-worker',
        label: 'Relancer le worker média',
        group: 'Maintenance',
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
        label: 'Passer en canvas',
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
        meta: 'C',
        icon: <Columns2 size={15} />,
        disabled: layoutMode !== 'compare' && (selectedCount < 2 || selectedCount > 6),
        run: layoutMode === 'compare' ? onExitCompare : onEnterCompare,
      },
      {
        id: layoutMode === 'focus' ? 'leave-focus' : 'focus',
        label: layoutMode === 'focus' ? 'Quitter le mode Focus' : 'Ouvrir la sélection en Focus',
        group: 'Disposition',
        meta: layoutMode === 'focus' ? 'Esc' : 'Entrée',
        icon: layoutMode === 'focus' ? <Minimize2 size={15} /> : <Maximize2 size={15} />,
        run: layoutMode === 'focus' ? onExitFocus : onEnterFocus,
      },
      {
        id: 'select-all',
        label:
          layoutMode === 'compare'
            ? 'Sélectionner tout — quittez la comparaison'
            : 'Sélectionner toutes les images chargées',
        group: 'Sélection',
        meta: '⌘/Ctrl A',
        icon: <Grid3X3 size={15} />,
        disabled: layoutMode === 'compare',
        run: onSelectAll,
      },
      {
        id: 'rename-selection',
        label: 'Renommer la sélection',
        group: 'Sélection',
        meta: '',
        icon: <FilePenLine size={15} />,
        disabled: !rootAvailable || selectedCount === 0,
        run: onOpenRename,
      },
      {
        id: 'reset-camera',
        label: 'Réinitialiser la caméra',
        group: 'Viewport',
        meta: '',
        icon: <RotateCw size={15} />,
        run: () => void onResetCamera(),
      },
      {
        id: 'rotate-clockwise',
        label: 'Tourner l’image à droite',
        group: 'Géométrie',
        meta: 'R',
        icon: <RotateCw size={15} />,
        run: () => void onRotate('clockwise'),
      },
      {
        id: 'rotate-counterclockwise',
        label: 'Tourner l’image à gauche',
        group: 'Géométrie',
        meta: '⇧ R',
        icon: <RotateCcw size={15} />,
        run: () => void onRotate('counterclockwise'),
      },
      {
        id: 'crop-original',
        label: 'Réinitialiser le recadrage',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
        run: () => onSetCrop(null),
      },
      {
        id: 'crop-square',
        label: 'Recadrer au format carré',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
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
        meta: '',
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
        id: 'diagnostic-console',
        label: diagnosticConsoleOpen
          ? 'Masquer le journal de diagnostic'
          : 'Afficher le journal de diagnostic',
        group: 'Interface',
        meta: 'Ctrl+Alt+J',
        icon: <Terminal size={15} />,
        run: onToggleDiagnosticConsole,
      },
    ],
    [
      diagnosticConsoleOpen,
      inspectorVisible,
      interfaceMode,
      layoutMode,
      onEnterCompare,
      onEnterFocus,
      onExitCompare,
      onExitFocus,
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
      onToggleSidebar,
      renameActive,
      rootAvailable,
      selectedCount,
      sidebarVisible,
      theme,
    ],
  );

  const normalizedQuery = query.trim().toLocaleLowerCase('fr');
  return useMemo(
    () =>
      commands.filter((command) =>
        `${command.label} ${command.group}`.toLocaleLowerCase('fr').includes(normalizedQuery),
      ),
    [commands, normalizedQuery],
  );
}
