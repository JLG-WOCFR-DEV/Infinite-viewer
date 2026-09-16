import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { ChevronLeft, ChevronRight } from 'lucide-react';

interface FocusNavigateControlsProps {
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly previousLabel: string;
  readonly nextLabel: string;
  readonly onNavigate: (delta: -1 | 1) => void;
  readonly counter: { readonly index: number; readonly total: number } | null;
  /** Displayed scale label, e.g. « 100 % »; empty hides the zoom part of the chip. */
  readonly zoomLabel?: string;
  readonly bottomInset?: number;
}

const styles = stylex.create({
  root: {
    position: 'absolute',
    inset: 0,
    zIndex: 12,
    pointerEvents: 'none',
  },
  previous: {
    position: 'absolute',
    left: 12,
    top: '50%',
    transform: 'translateY(-50%)',
  },
  next: {
    position: 'absolute',
    right: 12,
    top: '50%',
    transform: 'translateY(-50%)',
  },
  counter: {
    position: 'absolute',
    left: '50%',
    transform: 'translateX(-50%)',
    pointerEvents: 'none',
    paddingBlock: 4,
    paddingInline: 10,
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    fontVariantNumeric: 'tabular-nums',
    letterSpacing: '0.02em',
    userSelect: 'none',
  },
  button: {
    width: 40,
    height: 40,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    pointerEvents: 'auto',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    boxShadow: `0 8px 20px ${viewerTokens.shadow}`,
    cursor: 'pointer',
    userSelect: 'none',
    transition: 'background-color 120ms ease, color 120ms ease, border-color 120ms ease',
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
    ':disabled:hover': {
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
    '@media (prefers-reduced-motion: reduce)': {
      transitionDuration: '1ms',
    },
  },
});

export function FocusNavigateControls({
  canPrevious,
  canNext,
  previousLabel,
  nextLabel,
  onNavigate,
  counter,
  zoomLabel = '',
  bottomInset = 16,
}: FocusNavigateControlsProps) {
  const showChip = counter !== null || zoomLabel !== '';
  return (
    <nav {...stylex.props(styles.root)} aria-label="Navigation des images">
      <div {...stylex.props(styles.previous)}>
        <button
          type="button"
          data-testid="focus-navigate-previous"
          {...stylex.props(styles.button)}
          aria-label={previousLabel}
          disabled={!canPrevious}
          tabIndex={-1}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onNavigate(-1)}
        >
          <ChevronLeft size={18} strokeWidth={1.7} aria-hidden="true" />
        </button>
      </div>
      {showChip ? (
        <div
          data-testid="focus-photo-counter"
          {...stylex.props(styles.counter)}
          style={{ bottom: bottomInset }}
          aria-live="polite"
        >
          {counter ? (
            <span data-testid="focus-photo-position">
              {counter.index} / {counter.total}
            </span>
          ) : null}
          {counter && zoomLabel !== '' ? <span aria-hidden="true"> · </span> : null}
          {zoomLabel !== '' ? (
            <span data-testid="focus-zoom-percent" aria-label={`Zoom ${zoomLabel}`}>
              {zoomLabel}
            </span>
          ) : null}
        </div>
      ) : null}
      <div {...stylex.props(styles.next)}>
        <button
          type="button"
          data-testid="focus-navigate-next"
          {...stylex.props(styles.button)}
          aria-label={nextLabel}
          disabled={!canNext}
          tabIndex={-1}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onNavigate(1)}
        >
          <ChevronRight size={18} strokeWidth={1.7} aria-hidden="true" />
        </button>
      </div>
    </nav>
  );
}
