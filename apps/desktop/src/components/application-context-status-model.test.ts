import { describe, expect, it } from 'vitest';

import { resolveContextStatus } from './application-context-status-model';

describe('resolveContextStatus', () => {
  it('keeps scan progress and cancel available without a diagnostic bar', () => {
    expect(
      resolveContextStatus({
        libraryStatus: 'scanning',
        scanProgress: { processedCount: 12, totalCount: 40, committedCount: 10 },
        scanSummary: null,
        libraryError: null,
        focusNavigationError: null,
        mediaWorkerFailure: null,
      }),
    ).toEqual({
      kind: 'scanning',
      message: 'Indexation 12/40 · 10 au catalogue',
      action: 'cancel-scan',
      announcement: 'Indexation en cours',
    });
  });

  it('does not re-announce each processed image while a scan runs', () => {
    const first = resolveContextStatus({
      libraryStatus: 'scanning',
      scanProgress: { processedCount: 1, totalCount: 8, committedCount: 1 },
      scanSummary: null,
      libraryError: null,
      focusNavigationError: null,
      mediaWorkerFailure: null,
    });
    const later = resolveContextStatus({
      libraryStatus: 'scanning',
      scanProgress: { processedCount: 8, totalCount: 8, committedCount: 8 },
      scanSummary: null,
      libraryError: null,
      focusNavigationError: null,
      mediaWorkerFailure: null,
    });
    expect(first?.announcement).toBe('Indexation en cours');
    expect(later?.announcement).toBe(first?.announcement);
  });

  it('surfaces a persistent library error before diagnostics', () => {
    expect(
      resolveContextStatus({
        libraryStatus: 'error',
        scanProgress: null,
        scanSummary: null,
        libraryError: 'Ce dossier n’est plus accessible.',
        focusNavigationError: 'Navigation impossible.',
        mediaWorkerFailure: { code: 'decodeFailed', retryable: true },
      }),
    ).toMatchObject({
      kind: 'library-error',
      message: 'Ce dossier n’est plus accessible.',
      action: null,
    });
  });

  it('offers retry for a recoverable preview failure', () => {
    expect(
      resolveContextStatus({
        libraryStatus: 'ready',
        scanProgress: null,
        scanSummary: null,
        libraryError: null,
        focusNavigationError: null,
        mediaWorkerFailure: { code: 'decodeFailed', retryable: true },
      }),
    ).toEqual({
      kind: 'preview-error',
      message: 'Décodage de la preview impossible.',
      action: 'retry-preview',
      announcement: 'Décodage de la preview impossible.',
    });
  });

  it('hides once the library is idle without an error', () => {
    expect(
      resolveContextStatus({
        libraryStatus: 'idle',
        scanProgress: null,
        scanSummary: null,
        libraryError: null,
        focusNavigationError: null,
        mediaWorkerFailure: null,
      }),
    ).toBeNull();
  });
});

describe('file action context feedback', () => {
  it('announces a pending file action and its recoverable failure', () => {
    const input = {
      libraryStatus: 'ready',
      scanProgress: null,
      scanSummary: null,
      libraryError: null,
      focusNavigationError: null,
      mediaWorkerFailure: null,
    } as const;
    expect(resolveContextStatus({ ...input, fileActionPending: true })?.kind).toBe('file-action-pending');
    expect(resolveContextStatus({ ...input, fileActionError: 'Restauration impossible' })).toMatchObject({
      kind: 'file-action-error',
      message: 'Restauration impossible',
      announcement: 'Restauration impossible',
      action: null,
    });
  });
});
