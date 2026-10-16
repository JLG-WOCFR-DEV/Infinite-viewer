import type { ScanProgress, WorkerFailureCode } from '@infinite-viewer/contracts';

import { formatScanSummary, type LibraryScanSummary } from '../scan-summary';
import type { LibraryStatus } from '../stores/use-library-store';
import type { MediaWorkerFailure } from '../stores/use-media-worker-store';

export type ContextStatusAction = 'cancel-scan' | 'retry-preview';

export interface ContextStatus {
  readonly kind:
    | 'scanning'
    | 'scan-summary'
    | 'library-error'
    | 'navigation-error'
    | 'file-action-pending'
    | 'file-action-error'
    | 'preview-error';
  readonly message: string;
  readonly action: ContextStatusAction | null;
  readonly announcement: string;
}

export interface ContextStatusInput {
  readonly libraryStatus: LibraryStatus;
  readonly scanProgress: Pick<ScanProgress, 'processedCount' | 'totalCount' | 'committedCount'> | null;
  readonly scanSummary: LibraryScanSummary | null;
  readonly libraryError: string | null;
  readonly focusNavigationError: string | null;
  readonly fileActionPending?: boolean;
  readonly fileActionError?: string | null;
  readonly mediaWorkerFailure: MediaWorkerFailure | null;
}

export function previewFailureLabel(code: WorkerFailureCode): string {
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
    default:
      return 'Erreur de preview.';
  }
}

export function resolveContextStatus(input: ContextStatusInput): ContextStatus | null {
  if (input.libraryStatus === 'scanning') {
    const message = input.scanProgress
      ? `Indexation ${input.scanProgress.processedCount.toLocaleString('fr-FR')}/${input.scanProgress.totalCount.toLocaleString('fr-FR')} · ${input.scanProgress.committedCount.toLocaleString('fr-FR')} au catalogue`
      : 'Préparation de l’indexation…';
    return {
      kind: 'scanning',
      message,
      action: 'cancel-scan',
      announcement: 'Indexation en cours',
    };
  }
  if (input.libraryStatus === 'error' && input.libraryError) {
    return {
      kind: 'library-error',
      message: input.libraryError,
      action: null,
      announcement: input.libraryError,
    };
  }
  if (input.focusNavigationError) {
    return {
      kind: 'navigation-error',
      message: input.focusNavigationError,
      action: null,
      announcement: input.focusNavigationError,
    };
  }
  if (input.fileActionError)
    return {
      kind: 'file-action-error',
      message: input.fileActionError,
      action: null,
      announcement: input.fileActionError,
    };
  if (input.fileActionPending)
    return {
      kind: 'file-action-pending',
      message: 'Action sur le fichier en cours…',
      action: null,
      announcement: 'Action sur le fichier en cours',
    };
  if (input.mediaWorkerFailure) {
    const message = previewFailureLabel(input.mediaWorkerFailure.code);
    return {
      kind: 'preview-error',
      message,
      action: input.mediaWorkerFailure.retryable ? 'retry-preview' : null,
      announcement: message,
    };
  }
  if (input.libraryStatus === 'ready' && input.scanSummary) {
    const message = formatScanSummary(input.scanSummary);
    return {
      kind: 'scan-summary',
      message,
      action: null,
      announcement: message,
    };
  }
  return null;
}
