import type { BrowsePage, ScanFolderResult } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import { LibraryScanController, type LibraryScanAttempt } from './use-library-scan-controller';

const FIRST_SCAN: ScanFolderResult = {
  scanId: '00000000-0000-4000-8000-000000000001',
  rootId: 'first-root',
  rootPath: 'C:\\first',
  discoveredCount: 1,
  skippedCount: 0,
  issueCount: 0,
  removedLocationCount: 0,
  recoveredFromScanId: null,
  issues: [],
};

const SECOND_SCAN: ScanFolderResult = {
  ...FIRST_SCAN,
  scanId: '00000000-0000-4000-8000-000000000002',
  rootId: 'second-root',
  rootPath: 'C:\\second',
};

function deferred<T>(): {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
} {
  let resolvePromise: ((value: T) => void) | null = null;
  const promise = new Promise<T>((resolve) => {
    resolvePromise = resolve;
  });
  return {
    promise,
    resolve: (value) => {
      if (!resolvePromise) throw new TypeError('Deferred promise is not initialized.');
      resolvePromise(value);
    },
  };
}

function pageFor(rootId: string): BrowsePage {
  return { rootId, offset: 0, total: 0, assets: [] };
}

function createAttempt(overrides: Partial<LibraryScanAttempt> = {}): LibraryScanAttempt {
  return {
    isBlocked: () => false,
    runScan: async () => FIRST_SCAN,
    readInitialPage: async (rootId) => pageFor(rootId),
    onPrepare: vi.fn<LibraryScanAttempt['onPrepare']>(),
    onProgress: vi.fn<LibraryScanAttempt['onProgress']>(),
    onComplete: vi.fn<LibraryScanAttempt['onComplete']>(),
    onCancelled: vi.fn<LibraryScanAttempt['onCancelled']>(),
    onError: vi.fn<LibraryScanAttempt['onError']>(),
    ...overrides,
  };
}

describe('LibraryScanController', () => {
  it('prevents a superseded scan from reading or publishing stale catalogue state', async () => {
    const first = deferred<ScanFolderResult>();
    const second = deferred<ScanFolderResult>();
    const readInitialPage = vi.fn<LibraryScanAttempt['readInitialPage']>(async (rootId) => pageFor(rootId));
    const onComplete = vi.fn<LibraryScanAttempt['onComplete']>();
    const attempt = createAttempt({
      runScan: (folderGrantId) => (folderGrantId === 'first' ? first.promise : second.promise),
      readInitialPage,
      onComplete,
    });
    const controller = new LibraryScanController();

    const firstIngest = controller.ingest('first', attempt);
    const secondIngest = controller.ingest('second', attempt);
    second.resolve(SECOND_SCAN);
    await secondIngest;
    first.resolve(FIRST_SCAN);
    await firstIngest;

    expect(readInitialPage).toHaveBeenCalledTimes(1);
    expect(readInitialPage).toHaveBeenCalledWith('second-root');
    expect(onComplete).toHaveBeenCalledTimes(1);
    expect(onComplete).toHaveBeenCalledWith(SECOND_SCAN, pageFor('second-root'));
    expect(attempt.onCancelled).not.toHaveBeenCalled();
    expect(attempt.onError).not.toHaveBeenCalled();
  });

  it('reports an explicit cancellation without publishing an error', async () => {
    const attempt = createAttempt({
      runScan: (_folderGrantId, _onProgress, signal) =>
        new Promise((_resolve, reject) => {
          signal.addEventListener('abort', () => reject(new Error('aborted')), { once: true });
        }),
    });
    const controller = new LibraryScanController();

    const ingest = controller.ingest('folder', attempt);
    controller.cancel();
    await ingest;

    expect(attempt.onCancelled).toHaveBeenCalledTimes(1);
    expect(attempt.onComplete).not.toHaveBeenCalled();
    expect(attempt.onError).not.toHaveBeenCalled();
  });
});
