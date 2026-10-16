import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { AlertTriangle, LoaderCircle } from 'lucide-react';

import { resolveContextStatus, type ContextStatusInput } from './application-context-status-model';

interface ApplicationContextStatusProps extends ContextStatusInput {
  readonly presentation?: boolean;
  readonly trashRecoveryPending?: number;
  readonly onOpenTrashHistory?: () => void;
  readonly onCancelLibraryScan: () => void;
  readonly onRetryFailedPreviews: () => void;
}

const styles = stylex.create({
  banner: {
    gridRow: '-3 / -2',
    minWidth: 0,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    minHeight: 28,
    padding: '0 10px',
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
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
  presentation = false,
  trashRecoveryPending = 0,
  onOpenTrashHistory,
  libraryStatus,
  scanProgress,
  scanSummary,
  libraryError,
  focusNavigationError,
  mediaWorkerFailure,
  fileActionError = null,
  fileActionPending = false,
  onCancelLibraryScan,
  onRetryFailedPreviews,
}: ApplicationContextStatusProps) {
  const resolved = resolveContextStatus({
    libraryStatus,
    scanProgress,
    scanSummary,
    libraryError,
    focusNavigationError,
    mediaWorkerFailure,
    fileActionError,
    fileActionPending,
  });
  const recoveryMessage = `${trashRecoveryPending} action${trashRecoveryPending === 1 ? '' : 's'} de corbeille à vérifier.`;
  const status =
    (resolved?.kind === 'scan-summary' && trashRecoveryPending > 0 ? null : resolved) ??
    (trashRecoveryPending > 0
      ? ({
          kind: 'trash-recovery',
          message: recoveryMessage,
          announcement: recoveryMessage,
          action: 'open-history',
        } as const)
      : null);
  if (!status || (presentation && status.kind === 'scan-summary')) return null;

  const tone =
    status.kind === 'library-error' ||
    status.kind === 'navigation-error' ||
    status.kind === 'file-action-error'
      ? styles.error
      : null;
  const warning = status.kind === 'preview-error' ? styles.warning : null;

  return (
    <div data-testid="atlas-context-status" {...stylex.props(styles.banner)}>
      <output aria-live="polite" aria-atomic="true" {...stylex.props(styles.announcement)}>
        {status.announcement}
      </output>
      {status.kind === 'scanning' || status.kind === 'file-action-pending' ? (
        <LoaderCircle size={12} {...stylex.props(styles.spinning)} />
      ) : null}
      {status.kind === 'library-error' ||
      status.kind === 'navigation-error' ||
      status.kind === 'file-action-error' ||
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
      {status.action === 'open-history' ? (
        <button
          type="button"
          data-testid="trash-recovery-open"
          onClick={onOpenTrashHistory}
          {...stylex.props(styles.action)}
        >
          Vérifier
        </button>
      ) : null}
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
