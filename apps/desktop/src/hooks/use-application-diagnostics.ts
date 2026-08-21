import type { ViewportSyncResult } from '@infinite-viewer/contracts';

import { useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';
import { useDiagnosticRuntimeSnapshot } from './use-diagnostic-runtime-snapshot';

export function useApplicationDiagnostics(rendererState: ViewportSyncResult) {
  const libraryStatus = useLibraryStore((state) => state.status);
  const libraryTotal = useLibraryStore((state) => state.total);
  const libraryError = useLibraryStore((state) => state.error);
  const scanIssueCount = useLibraryStore((state) => state.issues.length);
  const selectedCount = useLibraryStore((state) => state.selectedLocationKeys.length);
  const mediaWorkerStatus = useMediaWorkerStore((state) => state.status);
  const mediaCompletedJobs = useMediaWorkerStore((state) => state.completedJobs);
  const mediaFailedJobs = useMediaWorkerStore((state) => state.failedJobs);
  const errorCount = useDiagnosticLogStore(
    (state) => state.entries.filter((entry) => entry.level === 'error').length,
  );
  const probe = useDiagnosticLogStore((state) => state.probe);
  const snapshot = useDiagnosticRuntimeSnapshot({
    runtime: typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined ? 'tauri' : 'browser',
    libraryStatus,
    libraryTotal,
    libraryError,
    scanIssueCount,
    selectedCount,
    mediaWorkerStatus,
    mediaCompletedJobs,
    mediaFailedJobs,
    rendererState,
    probe,
  });
  return { errorCount, snapshot };
}
