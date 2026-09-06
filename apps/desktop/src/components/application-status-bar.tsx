import type {
  MediaWorkerStatus,
  ScanProgress,
  ViewportSyncResult,
  WorkerFailureCode,
} from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import {
  AlertTriangle,
  Info,
  LoaderCircle,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  Settings2,
  Terminal,
} from 'lucide-react';

import { formatScanSummary, type LibraryScanSummary } from '../scan-summary';
import type { LibraryStatus } from '../stores/use-library-store';
import type { MediaWorkerFailure } from '../stores/use-media-worker-store';

interface ApplicationStatusBarProps {
  readonly visible: boolean;
  readonly diagnosticConsoleOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly diagnosticErrorCount: number;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly libraryStatus: LibraryStatus;
  readonly scanProgress: ScanProgress | null;
  readonly scanSummary: LibraryScanSummary | null;
  readonly libraryError: string | null;
  readonly focusNavigationError: string | null;
  readonly scanIssueCount: number;
  readonly mediaWorkerFailure: MediaWorkerFailure | null;
  readonly mediaWorkerStatus: MediaWorkerStatus;
  readonly libraryTotal: number;
  readonly rendererState: ViewportSyncResult;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onToggleSidebar: () => void;
  readonly onToggleInspector: () => void;
  readonly onCancelLibraryScan: () => void;
  readonly onRetryFailedPreviews: () => void;
  readonly onRestartMediaWorker: () => void;
  readonly onOpenPreferences: () => void;
}

const styles = stylex.create({
  status: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: '0 10px',
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    userSelect: 'none',
  },
  hidden: {
    minHeight: 0,
    overflow: 'hidden',
    visibility: 'hidden',
    pointerEvents: 'none',
  },
  spacer: {
    flex: 1,
  },
  strong: {
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
  },
  action: {
    minHeight: 24,
    padding: '0 2px',
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    font: 'inherit',
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
  },
  error: {
    color: viewerTokens.danger,
  },
  warning: {
    color: viewerTokens.warning,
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

function mediaFailureLabel(code: WorkerFailureCode): string {
  switch (code) {
    case 'queueFull':
      return 'File média saturée.';
    case 'sourceMissing':
      return 'Fichier introuvable. Réindexez le dossier.';
    case 'sourceDenied':
      return 'Accès au fichier refusé.';
    case 'sourceChanged':
      return 'Fichier modifié. Réindexez le dossier.';
    case 'sourceIdentityUnavailable':
      return 'Identité native indisponible. Réindexez le dossier.';
    case 'sourceNotRegular':
      return 'Source non prise en charge.';
    case 'sourceLimitExceeded':
      return 'Image trop volumineuse.';
    case 'unsupportedFormat':
      return 'Format non pris en charge.';
    case 'decodeFailed':
      return 'Décodage de la preview impossible.';
    case 'io':
      return 'Lecture du fichier impossible.';
    case 'invalidRequest':
      return 'Demande de preview invalide.';
  }
  return 'Erreur de preview.';
}

export function ApplicationStatusBar({
  visible,
  diagnosticConsoleOpen,
  preferencesOpen,
  diagnosticErrorCount,
  sidebarVisible,
  inspectorVisible,
  libraryStatus,
  scanProgress,
  scanSummary,
  libraryError,
  focusNavigationError,
  scanIssueCount,
  mediaWorkerFailure,
  mediaWorkerStatus,
  libraryTotal,
  rendererState,
  onToggleDiagnosticConsole,
  onToggleSidebar,
  onToggleInspector,
  onCancelLibraryScan,
  onRetryFailedPreviews,
  onRestartMediaWorker,
  onOpenPreferences,
}: ApplicationStatusBarProps) {
  return (
    <footer
      data-testid="atlas-status"
      {...stylex.props(styles.status, !visible && styles.hidden)}
      aria-hidden={!visible}
      inert={!visible}
    >
      <IconButton
        label={
          diagnosticConsoleOpen
            ? 'Masquer le journal de diagnostic'
            : diagnosticErrorCount > 0
              ? `Afficher le journal de diagnostic (${diagnosticErrorCount} erreur(s))`
              : 'Afficher le journal de diagnostic'
        }
        icon={<Terminal size={14} />}
        active={diagnosticConsoleOpen}
        data-testid="diagnostic-console-toggle"
        onClick={onToggleDiagnosticConsole}
      />
      <IconButton
        label={sidebarVisible ? 'Masquer la barre latérale' : 'Afficher la barre latérale'}
        icon={sidebarVisible ? <PanelLeftClose size={14} /> : <PanelLeftOpen size={14} />}
        onClick={onToggleSidebar}
      />
      <IconButton
        label={inspectorVisible ? 'Masquer l’inspecteur' : 'Afficher l’inspecteur'}
        icon={inspectorVisible ? <PanelRightClose size={14} /> : <PanelRightOpen size={14} />}
        onClick={onToggleInspector}
      />
      <IconButton
        data-testid="preferences-status-trigger"
        label="Personnaliser Infinite Viewer"
        icon={<Settings2 size={14} />}
        active={preferencesOpen}
        aria-expanded={preferencesOpen}
        onClick={onOpenPreferences}
      />
      {libraryStatus === 'scanning' ? (
        <>
          <output aria-live="polite" data-testid="library-scan-progress">
            <LoaderCircle size={12} {...stylex.props(styles.spinning)} />{' '}
            {scanProgress
              ? `Indexation ${scanProgress.processedCount.toLocaleString('fr-FR')}/${scanProgress.totalCount.toLocaleString('fr-FR')} · ${scanProgress.committedCount.toLocaleString('fr-FR')} au catalogue`
              : 'Préparation de l’indexation…'}
          </output>
          <button
            type="button"
            data-testid="library-scan-cancel"
            {...stylex.props(styles.action)}
            onClick={onCancelLibraryScan}
          >
            Annuler
          </button>
        </>
      ) : null}
      {libraryStatus === 'ready' && scanSummary ? (
        <output aria-live="polite" data-testid="library-scan-summary">
          {formatScanSummary(scanSummary)}
        </output>
      ) : null}
      {libraryStatus === 'error' && libraryError ? (
        <span {...stylex.props(styles.error)}>
          <AlertTriangle size={12} /> {libraryError}
        </span>
      ) : null}
      {focusNavigationError ? (
        <span {...stylex.props(styles.error)}>
          <AlertTriangle size={12} /> {focusNavigationError}
        </span>
      ) : null}
      {scanIssueCount > 0 ? (
        <span {...stylex.props(styles.warning)}>
          <AlertTriangle size={12} /> {scanIssueCount.toLocaleString('fr-FR')} avertissement(s)
        </span>
      ) : null}
      {mediaWorkerFailure ? (
        <output aria-live="polite" {...stylex.props(styles.warning)}>
          <AlertTriangle size={12} /> {mediaFailureLabel(mediaWorkerFailure.code)}
          {mediaWorkerFailure.retryable ? (
            <button
              type="button"
              data-testid="media-preview-retry"
              {...stylex.props(styles.action)}
              onClick={onRetryFailedPreviews}
            >
              Réessayer
            </button>
          ) : null}
        </output>
      ) : null}
      <span>
        Média{' '}
        <strong data-testid="media-worker-health" {...stylex.props(styles.strong)}>
          {mediaWorkerStatus.health}
        </strong>
        {mediaWorkerStatus.available
          ? ` · ${mediaWorkerStatus.activeJobs}/${mediaWorkerStatus.queuedJobs}`
          : mediaWorkerStatus.nextRestartDelayMs !== null
            ? ` · reprise dans ${Math.ceil(mediaWorkerStatus.nextRestartDelayMs / 1000)} s`
            : ' · indisponible'}
        {mediaWorkerStatus.restartCount > 0 ? ` · r${mediaWorkerStatus.restartCount}` : ''}
      </span>
      {mediaWorkerStatus.health === 'crashed' || mediaWorkerStatus.health === 'degraded' ? (
        <button
          type="button"
          data-testid="media-worker-restart"
          {...stylex.props(styles.action)}
          onClick={onRestartMediaWorker}
        >
          Relancer
        </button>
      ) : null}
      <span>
        Catalogue{' '}
        <strong data-testid="library-total" {...stylex.props(styles.strong)}>
          {libraryTotal.toLocaleString('fr-FR')}
        </strong>
      </span>
      <span>
        Renderer{' '}
        <strong data-testid="renderer-backend" {...stylex.props(styles.strong)}>
          {rendererState.backend}
        </strong>
      </span>
      <span>
        Instances <strong {...stylex.props(styles.strong)}>{rendererState.instanceCount}</strong>
      </span>
      <span>
        CPU{' '}
        <strong data-testid="renderer-cpu" {...stylex.props(styles.strong)}>
          {rendererState.lastFrameCpuMs.toFixed(2)} ms
        </strong>
      </span>
      <span {...stylex.props(styles.spacer)} />
      <span>{rendererState.adapter}</span>
      <Info size={13} aria-hidden="true" />
    </footer>
  );
}
