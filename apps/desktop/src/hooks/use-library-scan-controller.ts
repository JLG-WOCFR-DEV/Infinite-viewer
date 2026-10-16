import type { BrowsePage, ScanFolderResult, ScanProgress } from '@infinite-viewer/contracts';
import { useCallback, useRef } from 'react';

import { useLibraryStore } from '../stores/use-library-store';

export interface LibraryScanAttempt {
  readonly isBlocked: () => boolean;
  readonly runScan: (
    folderGrantId: string,
    onProgress: (progress: ScanProgress) => void,
    signal: AbortSignal,
  ) => Promise<ScanFolderResult>;
  readonly readInitialPage: (rootId: string) => Promise<BrowsePage>;
  readonly onPrepare: () => void;
  readonly onProgress: (progress: ScanProgress) => void;
  readonly onComplete: (scan: ScanFolderResult, page: BrowsePage) => void;
  readonly onCancelled: () => void;
  readonly onError: (message: string) => void;
}

export class LibraryScanController {
  private generation = 0;
  private activeAbort: AbortController | null = null;

  cancel(): void {
    this.activeAbort?.abort();
  }

  invalidate(): void {
    this.activeAbort?.abort();
    this.generation += 1;
  }

  async ingest(folderGrantId: string, attempt: LibraryScanAttempt): Promise<void> {
    if (attempt.isBlocked()) return;

    this.activeAbort?.abort();
    const generation = this.generation + 1;
    this.generation = generation;
    attempt.onPrepare();

    const scanAbort = new AbortController();
    this.activeAbort = scanAbort;
    try {
      const scan = await attempt.runScan(
        folderGrantId,
        (progress) => {
          if (this.generation === generation) attempt.onProgress(progress);
        },
        scanAbort.signal,
      );
      if (this.generation !== generation || attempt.isBlocked()) return;

      const page = await attempt.readInitialPage(scan.rootId);
      if (this.generation !== generation || attempt.isBlocked()) return;

      attempt.onComplete(scan, page);
    } catch (error: unknown) {
      if (this.generation !== generation) return;
      if (scanAbort.signal.aborted) {
        attempt.onCancelled();
        return;
      }
      attempt.onError(error instanceof Error ? error.message : String(error));
    } finally {
      if (this.activeAbort === scanAbort) this.activeAbort = null;
    }
  }
}

export interface UseLibraryScanControllerOptions {
  readonly rootAvailable: boolean;
  readonly isBlocked: LibraryScanAttempt['isBlocked'];
  readonly runScan: LibraryScanAttempt['runScan'];
  readonly readInitialPage: LibraryScanAttempt['readInitialPage'];
  readonly onPrepare: () => void;
}

export interface LibraryScanActions {
  readonly ingestFolderGrant: (folderGrantId: string) => Promise<void>;
  readonly rescanFolderGrant: (folderGrantId: string) => Promise<void>;
  readonly cancelLibraryScan: () => void;
  readonly invalidateLibraryScan: () => void;
}

export function useLibraryScanController({
  rootAvailable,
  isBlocked,
  runScan,
  readInitialPage,
  onPrepare,
}: UseLibraryScanControllerOptions): LibraryScanActions {
  const setLibraryStatus = useLibraryStore((state) => state.setStatus);
  const setScanProgress = useLibraryStore((state) => state.setScanProgress);
  const setLibrary = useLibraryStore((state) => state.setLibrary);
  const setLibraryError = useLibraryStore((state) => state.setError);
  const controllerRef = useRef<LibraryScanController | null>(null);
  if (controllerRef.current === null) controllerRef.current = new LibraryScanController();
  const controller = controllerRef.current;

  const prepareLibraryScan = useCallback(() => {
    onPrepare();
    setLibraryStatus('scanning');
  }, [onPrepare, setLibraryStatus]);
  const completeLibraryScan = useCallback(
    (scan: ScanFolderResult, page: BrowsePage) => {
      setLibrary({
        rootId: scan.rootId,
        rootPath: scan.rootPath,
        total: page.total,
        offset: page.offset,
        assets: page.assets,
        issues: scan.issues,
        scanSummary: {
          discoveredCount: scan.discoveredCount,
          skippedCount: scan.skippedCount,
          removedLocationCount: scan.removedLocationCount,
          recoveredFromScanId: scan.recoveredFromScanId,
        },
      });
    },
    [setLibrary],
  );
  const handleLibraryScanCancelled = useCallback(() => {
    setLibraryStatus(rootAvailable ? 'ready' : 'idle');
  }, [rootAvailable, setLibraryStatus]);

  const ingestFolderGrant = useCallback(
    (folderGrantId: string) =>
      controller.ingest(folderGrantId, {
        isBlocked,
        runScan,
        readInitialPage,
        onPrepare: prepareLibraryScan,
        onProgress: setScanProgress,
        onComplete: completeLibraryScan,
        onCancelled: handleLibraryScanCancelled,
        onError: setLibraryError,
      }),
    [
      completeLibraryScan,
      controller,
      handleLibraryScanCancelled,
      isBlocked,
      prepareLibraryScan,
      readInitialPage,
      runScan,
      setLibraryError,
      setScanProgress,
    ],
  );
  const rescanFolderGrant = useCallback(
    (folderGrantId: string) => {
      const expectedRootId = useLibraryStore.getState().rootId;
      return controller.ingest(folderGrantId, {
        isBlocked,
        runScan,
        readInitialPage,
        onPrepare: () => setLibraryStatus('scanning'),
        onProgress: setScanProgress,
        onComplete: (result, page) => {
          if (result.rootId !== expectedRootId) throw new Error('La réanalyse concerne un autre dossier.');
          useLibraryStore.getState().completeSourceScan(result, page.total);
        },
        onCancelled: handleLibraryScanCancelled,
        onError: setLibraryError,
      });
    },
    [
      controller,
      handleLibraryScanCancelled,
      isBlocked,
      readInitialPage,
      runScan,
      setLibraryError,
      setLibraryStatus,
      setScanProgress,
    ],
  );
  const cancelLibraryScan = useCallback(() => controller.cancel(), [controller]);
  const invalidateLibraryScan = useCallback(() => controller.invalidate(), [controller]);

  return { ingestFolderGrant, rescanFolderGrant, cancelLibraryScan, invalidateLibraryScan };
}
