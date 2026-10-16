import type { LayoutMode } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Command, LocateFixed, RotateCw, Settings2, ZoomIn, ZoomOut } from 'lucide-react';

import { useUiStore, type FocusInspect } from '../stores/use-ui-store';
import { photoChromeStyles } from './photo-chrome.stylex';
import { FocusInspectControls } from './focus-inspect-controls';
import { LayoutSwitcher } from './layout-switcher';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;

interface SpatialViewDockProps {
  readonly layoutMode: LayoutMode;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationCount: number;
  readonly activePosition: number | null;
  readonly activeTotal: number;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly navigationScope: 'library' | 'selection';
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly zoomControlsVisible: boolean;
  readonly gridTargetHeight: number;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
  readonly onOpenCommandPalette: () => void;
  readonly onOpenPreferences: () => void;
  readonly onResetCamera: () => void;
  readonly onRevealSelection: () => void;
  readonly onZoom: (direction: -1 | 1) => void;
  readonly focusInspect: FocusInspect;
  readonly onFocusFit: () => void;
  readonly onFocusActualSize: () => void;
  readonly onFocusFill: () => void;
}

const styles = stylex.create({
  root: {
    position: 'absolute',
    left: '50%',
    bottom: 14,
    zIndex: 20,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    transform: 'translateX(-50%)',
    pointerEvents: 'auto',
  },
  photo: {
    top: 16,
    bottom: 'auto',
    left: 'auto',
    right: 16,
    maxWidth: 'calc(100% - 32px)',
    transform: 'none',
  },
  tools: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
    padding: 4,
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.surfaceRaised,
    boxShadow: `0 12px 32px ${viewerTokens.shadow}`,
  },
});

export function SpatialViewDock({
  layoutMode,
  selectedLocationKey,
  selectedLocationCount,
  activePosition,
  activeTotal,
  canPrevious,
  canNext,
  navigationScope,
  commandPaletteOpen,
  preferencesOpen,
  zoomControlsVisible,
  gridTargetHeight,
  onNavigateFocus,
  onSelectLayout,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onOpenCommandPalette,
  onOpenPreferences,
  onResetCamera,
  onRevealSelection,
  onZoom,
  focusInspect,
  onFocusFit,
  onFocusActualSize,
  onFocusFill,
}: SpatialViewDockProps) {
  const autoHide = useUiStore((state) => state.autoHidePhotoControls);
  return (
    <div
      data-testid="spatial-view-dock"
      {...stylex.props(
        styles.root,
        layoutMode === 'focus' && styles.photo,
        layoutMode === 'focus' && autoHide && photoChromeStyles.fade,
      )}
      role="toolbar"
      aria-label="Vue spatiale"
    >
      {layoutMode !== 'focus' ? (
        <LayoutSwitcher
          floating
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
      <div {...stylex.props(styles.tools)}>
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
        {layoutMode === 'canvas' ? (
          <IconButton
            data-testid="canvas-reveal-selection"
            label="Centrer sur l’image sélectionnée"
            icon={<LocateFixed size={16} strokeWidth={1.7} />}
            disabled={!selectedLocationKey}
            onClick={onRevealSelection}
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
              data-testid="spatial-zoom-out"
              label={layoutMode === 'grid' ? 'Réduire les vignettes' : 'Dézoomer'}
              icon={<ZoomOut size={16} strokeWidth={1.7} />}
              onClick={() => onZoom(-1)}
            />
            {layoutMode === 'grid' ? (
              <span data-testid="spatial-thumbnail-size-value">×{(gridTargetHeight / 164).toFixed(1)}</span>
            ) : null}
            <IconButton
              data-testid="spatial-zoom-in"
              label={layoutMode === 'grid' ? 'Agrandir les vignettes' : 'Zoomer'}
              icon={<ZoomIn size={16} strokeWidth={1.7} />}
              onClick={() => onZoom(1)}
            />
          </>
        ) : null}
        <IconButton
          data-testid="spatial-preferences-trigger"
          label="Personnaliser Infinite Viewer"
          icon={<Settings2 size={16} strokeWidth={1.7} />}
          active={preferencesOpen}
          aria-expanded={preferencesOpen}
          onClick={onOpenPreferences}
        />
      </div>
    </div>
  );
}
