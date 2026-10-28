import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import type { ReactNode } from 'react';
import { IconButton } from '@infinite-viewer/ui';
import * as stylex from '@stylexjs/stylex';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import {
  FolderOpen,
  Image,
  LoaderCircle,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  Search,
  Settings2,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';

import type { InterfaceMode, FocusInspect } from '../stores/use-ui-store';
import type { LibraryStatus } from '../stores/use-library-store';
import { LayoutSwitcher } from './layout-switcher';
import { FocusInspectControls } from './focus-inspect-controls';
import { ViewerOptionsMenu } from './viewer-options-menu';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;

interface ApplicationToolbarProps {
  readonly sessionNotice?: ReactNode;
  readonly visible: boolean;
  readonly layoutMode: LayoutMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationCount: number;
  readonly activePosition: number | null;
  readonly activeTotal: number;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly navigationScope: 'library' | 'selection';
  readonly libraryStatus: LibraryStatus;
  readonly renameActive: boolean;
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly zoomControlsVisible: boolean;
  readonly gridTargetHeight: number;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onOpenFolder: () => void;
  readonly onOpenImage: () => void;
  readonly onOpenCommandPalette: () => void;
  readonly onOpenPreferences: () => void;
  readonly onResetCamera: () => void;
  readonly onOpenTrashHistory?: (() => void) | undefined;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleSidebar: () => void;
  readonly onToggleInspector: () => void;
  readonly onToggleInterfaceMode: () => void;
  readonly onZoom: (direction: -1 | 1) => void;
  readonly focusInspect: FocusInspect;
  readonly onFocusFit: () => void;
  readonly onFocusActualSize: () => void;
  readonly onFocusFill: () => void;
}

const styles = stylex.create({
  toolbar: {
    display: 'grid',
    gridTemplateColumns: '1fr auto 1fr',
    alignItems: 'center',
    padding: '0 10px',
    backgroundColor: viewerTokens.chrome,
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
  densityValue: {
    minWidth: 36,
    padding: '0 4px',
    fontSize: 11,
    fontVariantNumeric: 'tabular-nums',
    color: viewerTokens.textMuted,
    textAlign: 'center',
  },
});

export function ApplicationToolbar({
  sessionNotice,
  visible,
  layoutMode,
  interfaceMode,
  theme,
  selectedLocationKey,
  selectedLocationCount,
  activePosition,
  activeTotal,
  canPrevious,
  canNext,
  navigationScope,
  libraryStatus,
  renameActive,
  commandPaletteOpen,
  preferencesOpen,
  sidebarVisible,
  inspectorVisible,
  zoomControlsVisible,
  gridTargetHeight,
  onNavigateFocus,
  onSelectLayout,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onOpenFolder,
  onOpenImage,
  onOpenCommandPalette,
  onOpenPreferences,
  onResetCamera,
  onOpenTrashHistory,
  onSetTheme,
  onToggleSidebar,
  onToggleInspector,
  onToggleInterfaceMode,
  onZoom,
  focusInspect,
  onFocusFit,
  onFocusActualSize,
  onFocusFill,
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
          data-testid="open-image"
          label="Ouvrir une image"
          icon={<Image size={16} strokeWidth={1.7} />}
          disabled={renameActive}
          onClick={onOpenImage}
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
          canPrevious={canPrevious}
          canNext={canNext}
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
        {sessionNotice}
        {interfaceMode === 'gallery' ? (
          <IconButton
            data-testid="command-palette-trigger"
            label="Rechercher ou commander"
            icon={<Search size={16} strokeWidth={1.7} />}
            active={commandPaletteOpen}
            aria-expanded={commandPaletteOpen}
            onClick={onOpenCommandPalette}
          />
        ) : null}
        {layoutMode === 'focus' ? (
          <FocusInspectControls
            inspect={focusInspect}
            onFit={onFocusFit}
            onFill={onFocusFill}
            onActualSize={onFocusActualSize}
          />
        ) : null}
        {zoomControlsVisible ? (
          <>
            <IconButton
              data-testid="zoom-out"
              label={layoutMode === 'grid' ? 'Réduire les vignettes' : 'Dézoomer'}
              icon={<ZoomOut size={16} strokeWidth={1.7} />}
              onClick={() => onZoom(-1)}
            />
            {layoutMode === 'grid' ? (
              <span data-testid="thumbnail-size-value" {...stylex.props(styles.densityValue)}>
                ×{(gridTargetHeight / 164).toFixed(1)}
              </span>
            ) : null}
            <IconButton
              data-testid="zoom-in"
              label={layoutMode === 'grid' ? 'Agrandir les vignettes' : 'Zoomer'}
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
          data-testid="preferences-trigger"
          label="Personnaliser Infinite Viewer"
          icon={<Settings2 size={16} strokeWidth={1.7} />}
          active={preferencesOpen}
          aria-expanded={preferencesOpen}
          onClick={onOpenPreferences}
        />
        <ViewerOptionsMenu
          interfaceMode={interfaceMode}
          theme={theme}
          onResetCamera={onResetCamera}
          onOpenTrashHistory={onOpenTrashHistory}
          onSetTheme={onSetTheme}
          onToggleInterfaceMode={onToggleInterfaceMode}
        />
      </div>
    </header>
  );
}
