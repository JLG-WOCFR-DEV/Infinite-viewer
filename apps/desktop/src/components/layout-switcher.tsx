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
  Link2,
  Unlink,
  Maximize2,
  Minimize2,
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
  const compareLinked = useUiStore((state) => state.compareLinked);
  const toggleCompareLinked = useUiStore((state) => state.toggleCompareLinked);
  const compareLinkLabel = compareLinked ? 'Même détail' : 'Détail libre';
  const compareEligible = selectedLocationCount >= 2 && selectedLocationCount <= 6;
  const navigationVisible = layoutMode === 'compare';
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
      {layoutMode === 'compare' ? (
        <IconButton
          data-testid="compare-link"
          label={compareLinkLabel}
          icon={
            compareLinked ? <Link2 size={16} strokeWidth={1.7} /> : <Unlink size={16} strokeWidth={1.7} />
          }
          active={compareLinked}
          onClick={toggleCompareLinked}
        />
      ) : null}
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
        </>
      ) : null}
    </fieldset>
  );
}
