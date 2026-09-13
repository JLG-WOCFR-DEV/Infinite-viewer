import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { AlertTriangle, LoaderCircle } from 'lucide-react';

import { resolveContextStatus, type ContextStatusInput } from './application-context-status-model';

interface ApplicationContextStatusProps extends ContextStatusInput {
  readonly statusBarVisible: boolean;
  readonly onCancelLibraryScan: () => void;
  readonly onRetryFailedPreviews: () => void;
}

const styles = stylex.create({
  banner: {
    position: 'fixed',
    insetInline: 0,
    zIndex: 24,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    minHeight: 28,
    padding: '0 10px',
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
  },
  aboveStatus: {
    bottom: viewerTokens.statusHeight,
  },
  flush: {
    bottom: 0,
  },
  message: {
    minWidth: 0,
    flex: 1,
  },
  error: {
    color: viewerTokens.danger,
  },
  warning: {
    color: viewerTokens.warning,
  },
  action: {
    minHeight: 24,
    padding: '0 2px',
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    font: 'inherit',
    cursor: 'pointer',
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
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
  announcement: {
    position: 'absolute',
    width: 1,
    height: 1,
    overflow: 'hidden',
    clip: 'rect(0 0 0 0)',
  },
});

export function ApplicationContextStatus({
  statusBarVisible,
  libraryStatus,
  scanProgress,
  scanSummary,
  libraryError,
  focusNavigationError,
  mediaWorkerFailure,
  onCancelLibraryScan,
  onRetryFailedPreviews,
}: ApplicationContextStatusProps) {
  const status = resolveContextStatus({
    libraryStatus,
    scanProgress,
    scanSummary,
    libraryError,
    focusNavigationError,
    mediaWorkerFailure,
  });
  if (!status) return null;

  const tone = status.kind === 'library-error' || status.kind === 'navigation-error' ? styles.error : null;
  const warning = status.kind === 'preview-error' ? styles.warning : null;

  return (
    <div
      data-testid="atlas-context-status"
      {...stylex.props(styles.banner, statusBarVisible ? styles.aboveStatus : styles.flush)}
    >
      <output aria-live="polite" aria-atomic="true" {...stylex.props(styles.announcement)}>
        {status.announcement}
      </output>
      {status.kind === 'scanning' ? <LoaderCircle size={12} {...stylex.props(styles.spinning)} /> : null}
      {status.kind === 'library-error' ||
      status.kind === 'navigation-error' ||
      status.kind === 'preview-error' ? (
        <AlertTriangle size={12} />
      ) : null}
      <span
        {...stylex.props(styles.message, tone, warning)}
        data-testid={
          status.kind === 'scanning'
            ? 'library-scan-progress'
            : status.kind === 'scan-summary'
              ? 'library-scan-summary'
              : undefined
        }
      >
        {status.message}
      </span>
      {status.action === 'cancel-scan' ? (
        <button
          type="button"
          data-testid="library-scan-cancel"
          {...stylex.props(styles.action)}
          onClick={onCancelLibraryScan}
        >
          Annuler
        </button>
      ) : null}
      {status.action === 'retry-preview' ? (
        <button
          type="button"
          data-testid="media-preview-retry"
          {...stylex.props(styles.action)}
          onClick={onRetryFailedPreviews}
        >
          Réessayer
        </button>
      ) : null}
    </div>
  );
}
