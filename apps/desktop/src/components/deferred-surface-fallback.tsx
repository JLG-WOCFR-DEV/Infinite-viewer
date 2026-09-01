import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { LoaderCircle } from 'lucide-react';
import { useEffect } from 'react';

interface DeferredSurfaceFallbackProps {
  readonly label: string;
  readonly overlay?: boolean;
  readonly onCancel?: () => void;
}

const styles = stylex.create({
  panel: {
    minWidth: 0,
    minHeight: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 8,
    padding: 16,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeLabel,
  },
  overlayBackdrop: {
    position: 'fixed',
    inset: 0,
    zIndex: 200,
    display: 'grid',
    placeItems: 'start center',
    width: 'auto',
    maxWidth: 'none',
    height: 'auto',
    maxHeight: 'none',
    margin: 0,
    padding: 0,
    paddingTop: 'min(16vh, 148px)',
    borderWidth: 0,
    backgroundColor: 'rgb(0 0 0 / 30%)',
  },
  overlayPanel: {
    minWidth: 260,
    minHeight: 54,
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
  },
  spinner: {
    flex: '0 0 auto',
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
  cancel: {
    minHeight: 28,
    marginLeft: 8,
    padding: '0 8px',
    borderWidth: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
  },
});

export function DeferredSurfaceFallback({ label, overlay = false, onCancel }: DeferredSurfaceFallbackProps) {
  useEffect(() => {
    if (!overlay || !onCancel) return undefined;
    const handleEscape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.isComposing) return;
      event.preventDefault();
      onCancel();
    };
    window.addEventListener('keydown', handleEscape, true);
    return () => window.removeEventListener('keydown', handleEscape, true);
  }, [onCancel, overlay]);

  const content = (
    <div {...stylex.props(styles.panel, overlay && styles.overlayPanel)}>
      <LoaderCircle size={15} aria-hidden="true" {...stylex.props(styles.spinner)} />
      <output aria-live="polite">{label}</output>
      {onCancel ? (
        <button type="button" {...stylex.props(styles.cancel)} onClick={onCancel}>
          Annuler
        </button>
      ) : null}
    </div>
  );

  return overlay ? (
    <dialog open {...stylex.props(styles.overlayBackdrop)} aria-label={label}>
      {content}
    </dialog>
  ) : (
    content
  );
}
