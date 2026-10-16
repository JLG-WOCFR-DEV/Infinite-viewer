import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { ArrowLeft, ChevronLeft, ChevronRight, Pause, Play } from 'lucide-react';

import { useUiStore } from '../stores/use-ui-store';

interface FocusNavigateControlsProps {
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly previousLabel: string;
  readonly nextLabel: string;
  readonly onNavigate: (delta: -1 | 1) => void;
  readonly counter: { readonly index: number; readonly total: number } | null;
  /** Displayed scale label, e.g. « 100 % »; empty hides the zoom part of the chip. */
  readonly zoomLabel?: string;
  /** Quiet quality word, e.g. « aperçu », when the scale does not mean source pixels. */
  readonly zoomQualityLabel?: string;
  readonly zoomAriaLabel?: string;
  readonly zoomQualityHint?: string;
  readonly navigationScope: 'library' | 'selection';
}

const styles = stylex.create({
  root: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 4,
    width: 'fit-content',
    maxWidth: '100%',
    marginInline: 'auto',
    padding: 4,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.surfaceRaised,
    pointerEvents: 'auto',
  },
  counter: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    minWidth: 0,
    paddingInline: 8,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    fontVariantNumeric: 'tabular-nums',
    whiteSpace: 'nowrap',
  },
  navigationTarget: { display: 'inline-flex' },
});

export function FocusNavigateControls({
  canPrevious,
  canNext,
  previousLabel,
  nextLabel,
  onNavigate,
  counter,
  zoomLabel = '',
  zoomQualityLabel = '',
  zoomAriaLabel = '',
  zoomQualityHint = '',
  navigationScope,
}: FocusNavigateControlsProps) {
  const slideshowPlaying = useUiStore((state) => state.slideshowPlaying);
  const toggleSlideshow = useUiStore((state) => state.toggleSlideshow);
  const exitFocus = useUiStore((state) => state.exitFocus);
  const returnMode = useUiStore((state) => state.focusReturnMode);
  const showChip = counter !== null || zoomLabel !== '';
  return (
    <nav data-testid="photo-navigation" {...stylex.props(styles.root)} aria-label="Navigation des images">
      <IconButton
        data-testid="photo-return"
        label={
          returnMode === 'compare'
            ? 'Revenir à la comparaison'
            : returnMode === 'canvas'
              ? 'Revenir au canvas'
              : 'Revenir à la grille'
        }
        icon={<ArrowLeft size={16} strokeWidth={1.7} />}
        onClick={exitFocus}
      />
      <span data-testid="active-image-previous" {...stylex.props(styles.navigationTarget)}>
        <IconButton
          data-testid="focus-navigate-previous"
          label={previousLabel}
          icon={<ChevronLeft size={18} strokeWidth={1.7} />}
          disabled={!canPrevious}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onNavigate(-1)}
        />
      </span>
      <IconButton
        data-testid="slideshow-toggle"
        label={slideshowPlaying ? 'Arrêter le diaporama' : 'Lancer le diaporama'}
        icon={slideshowPlaying ? <Pause size={16} strokeWidth={1.7} /> : <Play size={16} strokeWidth={1.7} />}
        active={slideshowPlaying}
        onMouseDown={(event) => event.preventDefault()}
        onClick={toggleSlideshow}
      />
      <span data-testid="active-image-next" {...stylex.props(styles.navigationTarget)}>
        <IconButton
          data-testid="focus-navigate-next"
          label={nextLabel}
          icon={<ChevronRight size={18} strokeWidth={1.7} />}
          disabled={!canNext}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onNavigate(1)}
        />
      </span>
      {showChip ? (
        <div data-testid="focus-photo-counter" {...stylex.props(styles.counter)} aria-live="polite">
          {counter ? (
            <span data-testid="active-image-position" data-navigation-scope={navigationScope}>
              <span data-testid="focus-photo-position">
                {counter.index} / {counter.total}
              </span>
            </span>
          ) : null}
          {zoomLabel !== '' ? (
            <span data-testid="focus-zoom-percent" aria-label={zoomAriaLabel || `Zoom ${zoomLabel}`}>
              {zoomLabel}
              {zoomQualityLabel !== '' ? (
                <>
                  <span aria-hidden="true"> · </span>
                  <span data-testid="focus-zoom-quality" title={zoomQualityHint}>
                    {zoomQualityLabel}
                  </span>
                </>
              ) : null}
            </span>
          ) : null}
        </div>
      ) : null}
    </nav>
  );
}
