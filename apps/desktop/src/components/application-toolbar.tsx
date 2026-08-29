import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Command, FolderOpen, LoaderCircle, Moon, PanelsTopLeft, RotateCw, Sun } from 'lucide-react';

import type { InterfaceMode } from '../stores/use-ui-store';
import type { LibraryStatus } from '../stores/use-library-store';
import { LayoutSwitcher } from './layout-switcher';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;

interface ApplicationToolbarProps {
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
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onOpenFolder: () => void;
  readonly onOpenCommandPalette: () => void;
  readonly onResetCamera: () => void;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleInterfaceMode: () => void;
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
  mark: {
    width: 22,
    height: 22,
    display: 'grid',
    placeItems: 'center',
    color: viewerTokens.textMuted,
    fontSize: 11,
    fontWeight: 750,
    letterSpacing: '-0.04em',
  },
  titleGroup: {
    minWidth: 0,
  },
  title: {
    margin: 0,
    color: viewerTokens.text,
    fontSize: 13,
    fontWeight: 620,
    lineHeight: 1.2,
  },
  subtitle: {
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: 10,
    lineHeight: 1.2,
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
  onNavigateFocus,
  onSelectLayout,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onOpenFolder,
  onOpenCommandPalette,
  onResetCamera,
  onSetTheme,
  onToggleInterfaceMode,
}: ApplicationToolbarProps) {
  const folderBusy = libraryStatus === 'selecting' || libraryStatus === 'scanning';

  return (
    <header
      data-testid="atlas-toolbar"
      {...stylex.props(styles.toolbar, interfaceMode === 'spatial' && styles.spatialToolbar)}
      data-tauri-drag-region
      role="toolbar"
      aria-label="Outils Infinite Viewer"
    >
      <div {...stylex.props(styles.toolbarStart)}>
        <div data-testid="app-mark" {...stylex.props(styles.mark)} aria-hidden="true">
          ∞
        </div>
        <div {...stylex.props(styles.titleGroup)}>
          <p {...stylex.props(styles.title)}>Infinite Viewer</p>
          <p {...stylex.props(styles.subtitle)}>Bibliothèque locale</p>
        </div>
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
              label="Réinitialiser la caméra"
              icon={<RotateCw size={16} strokeWidth={1.7} />}
              onClick={onResetCamera}
            />
          </>
        ) : null}
        <IconButton
          data-testid="theme-toggle"
          label={theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre'}
          icon={theme === 'dark' ? <Sun size={16} /> : <Moon size={16} />}
          onClick={() => onSetTheme(theme === 'dark' ? 'light' : 'dark')}
        />
      </div>
    </header>
  );
}
