import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import * as stylex from '@stylexjs/stylex';
import {
  Command,
  FolderOpen,
  LoaderCircle,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  PanelsTopLeft,
  Scan,
  Settings2,
  Sun,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';

import type { InterfaceMode } from '../stores/use-ui-store';
import type { LibraryStatus } from '../stores/use-library-store';
import { LayoutSwitcher } from './layout-switcher';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;

interface ApplicationToolbarProps {
  readonly visible: boolean;
  readonly layoutMode: LayoutMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationCount: number;
  readonly activePosition: number | null;
  readonly activeTotal: number;
  readonly navigationScope: 'library' | 'selection';
  readonly libraryStatus: LibraryStatus;
  readonly renameActive: boolean;
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly zoomControlsVisible: boolean;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onOpenFolder: () => void;
  readonly onOpenCommandPalette: () => void;
  readonly onOpenPreferences: () => void;
  readonly onResetCamera: () => void;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleSidebar: () => void;
  readonly onToggleInspector: () => void;
  readonly onToggleInterfaceMode: () => void;
  readonly onZoom: (direction: -1 | 1) => void;
}

const styles = stylex.create({
  toolbar: {
    display: 'grid',
    gridTemplateColumns: '1fr auto 1fr',
    alignItems: 'center',
    padding: '0 10px',
    backgroundColor: 'transparent',
    userSelect: 'none',
  },
  hidden: {
    minHeight: 0,
    overflow: 'hidden',
    visibility: 'hidden',
    pointerEvents: 'none',
  },
  toolbarStart: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    minWidth: 0,
  },
  toolbarEnd: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'flex-end',
    gap: 3,
  },
  spatialToolbar: {
    gridTemplateColumns: '1fr auto',
  },
  spinning: {
    animationName: stylex.keyframes({
      to: { transform: 'rotate(360deg)' },
    }),
    animationDuration: '900ms',
    animationIterationCount: 'infinite',
    animationTimingFunction: 'linear',
    '@media (prefers-reduced-motion: reduce)': {
      animationDuration: '1ms',
      animationIterationCount: 1,
    },
  },
});

export function ApplicationToolbar({
  visible,
  layoutMode,
  interfaceMode,
  theme,
  selectedLocationKey,
  selectedLocationCount,
  activePosition,
  activeTotal,
  navigationScope,
  libraryStatus,
  renameActive,
  commandPaletteOpen,
  preferencesOpen,
  sidebarVisible,
  inspectorVisible,
  zoomControlsVisible,
  onNavigateFocus,
  onSelectLayout,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onOpenFolder,
  onOpenCommandPalette,
  onOpenPreferences,
  onResetCamera,
  onSetTheme,
  onToggleSidebar,
  onToggleInspector,
  onToggleInterfaceMode,
  onZoom,
}: ApplicationToolbarProps) {
  const folderBusy = libraryStatus === 'selecting' || libraryStatus === 'scanning';

  return (
    <header
      data-testid="atlas-toolbar"
      {...stylex.props(
        styles.toolbar,
        interfaceMode === 'spatial' && styles.spatialToolbar,
        !visible && styles.hidden,
      )}
      aria-hidden={!visible}
      inert={!visible}
      data-tauri-drag-region
      role="toolbar"
      aria-label="Outils Infinite Viewer"
    >
      <div {...stylex.props(styles.toolbarStart)}>
        <IconButton
          data-testid="sidebar-toggle"
          label={sidebarVisible ? 'Masquer la barre latérale' : 'Afficher la barre latérale'}
          icon={
            sidebarVisible ? (
              <PanelLeftClose size={16} strokeWidth={1.7} />
            ) : (
              <PanelLeftOpen size={16} strokeWidth={1.7} />
            )
          }
          onClick={onToggleSidebar}
        />
        <IconButton
          data-testid="open-folder"
          label="Ajouter un dossier"
          icon={
            folderBusy ? (
              <LoaderCircle size={16} {...stylex.props(styles.spinning)} />
            ) : (
              <FolderOpen size={16} strokeWidth={1.7} />
            )
          }
          disabled={renameActive || folderBusy}
          onClick={onOpenFolder}
        />
      </div>

      {interfaceMode === 'gallery' ? (
        <LayoutSwitcher
          layoutMode={layoutMode}
          selectedLocationKey={selectedLocationKey}
          selectedLocationCount={selectedLocationCount}
          activePosition={activePosition}
          activeTotal={activeTotal}
          navigationScope={navigationScope}
          onNavigateFocus={onNavigateFocus}
          onSelectLayout={onSelectLayout}
          onEnterCompare={onEnterCompare}
          onExitCompare={onExitCompare}
          onEnterFocus={onEnterFocus}
          onExitFocus={onExitFocus}
        />
      ) : null}

      <div {...stylex.props(styles.toolbarEnd)}>
        <IconButton
          data-testid="interface-mode-toggle"
          label={
            interfaceMode === 'spatial' ? 'Utiliser l’interface galerie' : 'Utiliser l’interface spatiale'
          }
          icon={<PanelsTopLeft size={16} strokeWidth={1.7} />}
          active={interfaceMode === 'spatial'}
          onClick={onToggleInterfaceMode}
        />
        {interfaceMode === 'gallery' ? (
          <>
            <IconButton
              data-testid="command-palette-trigger"
              label="Rechercher ou commander"
              icon={<Command size={16} strokeWidth={1.7} />}
              active={commandPaletteOpen}
              aria-expanded={commandPaletteOpen}
              onClick={onOpenCommandPalette}
            />
            <IconButton
              data-testid="camera-reset"
              label="Ajuster la vue"
              icon={<Scan size={16} strokeWidth={1.7} />}
              onClick={onResetCamera}
            />
          </>
        ) : null}
        {zoomControlsVisible ? (
          <>
            <IconButton
              data-testid="zoom-out"
              label="Dézoomer"
              icon={<ZoomOut size={16} strokeWidth={1.7} />}
              onClick={() => onZoom(-1)}
            />
            <IconButton
              data-testid="zoom-in"
              label="Zoomer"
              icon={<ZoomIn size={16} strokeWidth={1.7} />}
              onClick={() => onZoom(1)}
            />
          </>
        ) : null}
        <IconButton
          data-testid="inspector-toggle"
          label={inspectorVisible ? 'Masquer l’inspecteur' : 'Afficher l’inspecteur'}
          icon={
            inspectorVisible ? (
              <PanelRightClose size={16} strokeWidth={1.7} />
            ) : (
              <PanelRightOpen size={16} strokeWidth={1.7} />
            )
          }
          onClick={onToggleInspector}
        />
        <IconButton
          data-testid="theme-toggle"
          label={theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre'}
          icon={theme === 'dark' ? <Sun size={16} /> : <Moon size={16} />}
          onClick={() => onSetTheme(theme === 'dark' ? 'light' : 'dark')}
        />
        <IconButton
          data-testid="preferences-trigger"
          label="Personnaliser Infinite Viewer"
          icon={<Settings2 size={16} strokeWidth={1.7} />}
          active={preferencesOpen}
          aria-expanded={preferencesOpen}
          onClick={onOpenPreferences}
        />
      </div>
    </header>
  );
}
