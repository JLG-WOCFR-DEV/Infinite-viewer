import type { LayoutMode } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import {
  ChevronLeft,
  ChevronRight,
  Columns2,
  Columns3,
  Grid3X3,
  Maximize2,
  Minimize2,
  Pause,
  Play,
} from 'lucide-react';

import { useUiStore } from '../stores/use-ui-store';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;

interface LayoutSwitcherProps {
  readonly layoutMode: LayoutMode;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationCount: number;
  readonly activePosition: number | null;
  readonly activeTotal: number;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly navigationScope: 'library' | 'selection';
  readonly floating?: boolean;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly onSelectLayout: (layoutMode: BrowseLayoutMode) => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
}

const styles = stylex.create({
  root: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
    minInlineSize: 0,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    borderStyle: 'none',
  },
  floating: {
    padding: 4,
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.surfaceRaised,
    boxShadow: `0 12px 32px ${viewerTokens.shadow}`,
  },
  position: {
    minWidth: 38,
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    fontVariantNumeric: 'tabular-nums',
    textAlign: 'center',
  },
});

export function LayoutSwitcher({
  layoutMode,
  selectedLocationKey,
  selectedLocationCount,
  activePosition,
  activeTotal,
  canPrevious,
  canNext,
  navigationScope,
  floating = false,
  onNavigateFocus,
  onSelectLayout,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
}: LayoutSwitcherProps) {
  const slideshowPlaying = useUiStore((state) => state.slideshowPlaying);
  const toggleSlideshow = useUiStore((state) => state.toggleSlideshow);
  const compareEligible = selectedLocationCount >= 2 && selectedLocationCount <= 6;
  const navigationVisible = layoutMode === 'compare' || layoutMode === 'focus';
  const previousLabel = navigationScope === 'selection' ? 'Image comparée précédente' : 'Image précédente';
  const nextLabel = navigationScope === 'selection' ? 'Image comparée suivante' : 'Image suivante';
  const compareLabel =
    layoutMode === 'compare'
      ? 'Quitter la comparaison'
      : selectedLocationCount < 2
        ? 'Comparer — sélectionnez 2 à 6 images'
        : selectedLocationCount > 6
          ? `Comparer — ${selectedLocationCount.toLocaleString('fr-FR')} images sélectionnées, maximum 6`
          : `Comparer ${selectedLocationCount.toLocaleString('fr-FR')} images`;

  return (
    <fieldset
      data-testid="layout-switcher"
      data-floating={floating ? 'true' : 'false'}
      {...stylex.props(styles.root, floating && styles.floating)}
      aria-label="Mode de disposition"
    >
      {navigationVisible ? (
        <IconButton
          data-testid="active-image-previous"
          label={previousLabel}
          icon={<ChevronLeft size={16} strokeWidth={1.7} />}
          disabled={!canPrevious}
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
        data-testid="layout-compare"
        label={compareLabel}
        icon={<Columns2 size={16} strokeWidth={1.7} />}
        active={layoutMode === 'compare'}
        disabled={layoutMode !== 'compare' && !compareEligible}
        onClick={layoutMode === 'compare' ? onExitCompare : onEnterCompare}
      />
      <IconButton
        data-testid="layout-focus"
        label={layoutMode === 'focus' ? 'Quitter Photo' : 'Photo'}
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
      {navigationVisible ? (
        <>
          <output
            data-testid="active-image-position"
            data-navigation-scope={navigationScope}
            {...stylex.props(styles.position)}
            aria-label={`Image active ${activePosition === null ? 0 : activePosition + 1} sur ${activeTotal}`}
          >
            {activePosition === null ? '—' : activePosition + 1} / {activeTotal}
          </output>
          <IconButton
            data-testid="active-image-next"
            label={nextLabel}
            icon={<ChevronRight size={16} strokeWidth={1.7} />}
            disabled={!canNext}
            onClick={() => onNavigateFocus(1)}
          />
          {layoutMode === 'focus' ? (
            <IconButton
              data-testid="slideshow-toggle"
              label={slideshowPlaying ? 'Arrêter le diaporama' : 'Lancer le diaporama'}
              icon={
                slideshowPlaying ? (
                  <Pause size={16} strokeWidth={1.7} />
                ) : (
                  <Play size={16} strokeWidth={1.7} />
                )
              }
              active={slideshowPlaying}
              disabled={!selectedLocationKey}
              onClick={toggleSlideshow}
            />
          ) : null}
        </>
      ) : null}
    </fieldset>
  );
}
