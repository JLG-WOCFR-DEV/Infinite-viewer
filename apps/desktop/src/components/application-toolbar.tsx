import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import {
  ChevronLeft,
  ChevronRight,
  Columns3,
  Command,
  FolderOpen,
  Grid3X3,
  LoaderCircle,
  Maximize2,
  Minimize2,
  Moon,
  RotateCw,
  Sun,
} from 'lucide-react';

import type { LibraryStatus } from '../stores/use-library-store';

type BrowseLayoutMode = Exclude<LayoutMode, 'focus'>;

interface ApplicationToolbarProps {
  readonly layoutMode: LayoutMode;
  readonly theme: ThemeMode;
  readonly selectedLocationKey: string | null;
  readonly selectedLayoutIndex: number | null;
  readonly libraryTotal: number;
  readonly libraryStatus: LibraryStatus;
  readonly renameActive: boolean;
  readonly commandPaletteOpen: boolean;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onOpenFolder: () => void;
  readonly onOpenCommandPalette: () => void;
  readonly onResetCamera: () => void;
  readonly onSetTheme: (theme: ThemeMode) => void;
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
  toolbarCenter: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
    minInlineSize: 0,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    borderStyle: 'none',
  },
  toolbarEnd: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'flex-end',
    gap: 3,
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
  theme,
  selectedLocationKey,
  selectedLayoutIndex,
  libraryTotal,
  libraryStatus,
  renameActive,
  commandPaletteOpen,
  onNavigateFocus,
  onSelectLayout,
  onEnterFocus,
  onExitFocus,
  onOpenFolder,
  onOpenCommandPalette,
  onResetCamera,
  onSetTheme,
}: ApplicationToolbarProps) {
  const folderBusy = libraryStatus === 'selecting' || libraryStatus === 'scanning';

  return (
    <header
      data-testid="atlas-toolbar"
      {...stylex.props(styles.toolbar)}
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

      <fieldset
        data-testid="layout-switcher"
        {...stylex.props(styles.toolbarCenter)}
        aria-label="Mode de disposition"
      >
        {layoutMode === 'focus' ? (
          <IconButton
            label="Image précédente"
            icon={<ChevronLeft size={16} strokeWidth={1.7} />}
            disabled={selectedLayoutIndex === null || selectedLayoutIndex <= 0}
            onClick={() => onNavigateFocus(-1)}
          />
        ) : null}
        <IconButton
          data-testid="layout-grid"
          label="Grille"
          icon={<Grid3X3 size={16} strokeWidth={1.7} />}
          active={layoutMode === 'grid'}
          onClick={() => onSelectLayout('grid')}
        />
        <IconButton
          data-testid="layout-canvas"
          label="Canvas"
          icon={<Columns3 size={16} strokeWidth={1.7} />}
          active={layoutMode === 'canvas'}
          onClick={() => onSelectLayout('canvas')}
        />
        <IconButton
          data-testid="layout-focus"
          label={layoutMode === 'focus' ? 'Quitter Focus' : 'Focus'}
          icon={
            layoutMode === 'focus' ? (
              <Minimize2 size={16} strokeWidth={1.7} />
            ) : (
              <Maximize2 size={16} strokeWidth={1.7} />
            )
          }
          active={layoutMode === 'focus'}
          disabled={!selectedLocationKey}
          onClick={layoutMode === 'focus' ? onExitFocus : onEnterFocus}
        />
        {layoutMode === 'focus' ? (
          <IconButton
            label="Image suivante"
            icon={<ChevronRight size={16} strokeWidth={1.7} />}
            disabled={selectedLayoutIndex === null || selectedLayoutIndex >= Math.max(libraryTotal - 1, 0)}
            onClick={() => onNavigateFocus(1)}
          />
        ) : null}
      </fieldset>

      <div {...stylex.props(styles.toolbarEnd)}>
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
        <IconButton
          data-testid="command-palette-trigger"
          label="Rechercher ou commander"
          icon={<Command size={16} strokeWidth={1.7} />}
          active={commandPaletteOpen}
          aria-expanded={commandPaletteOpen}
          onClick={onOpenCommandPalette}
        />
        <IconButton
          label="Réinitialiser la caméra"
          icon={<RotateCw size={16} strokeWidth={1.7} />}
          onClick={onResetCamera}
        />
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
