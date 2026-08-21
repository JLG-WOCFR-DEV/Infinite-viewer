import type { MediaWorkerStatus, ViewportSyncResult } from '@infinite-viewer/contracts';
import { useMemo } from 'react';

import type { DiagnosticRuntimeSnapshot, DiagnosticViewportProbe } from '../diagnostics/diagnostic-report';

export interface DiagnosticRuntimeSnapshotInput {
  readonly runtime: DiagnosticRuntimeSnapshot['runtime'];
  readonly libraryStatus: string;
  readonly libraryTotal: number;
  readonly libraryError: string | null;
  readonly scanIssueCount: number;
  readonly selectedCount: number;
  readonly mediaWorkerStatus: Pick<
    MediaWorkerStatus,
    'health' | 'available' | 'activeJobs' | 'queuedJobs' | 'restartCount'
  >;
  readonly mediaCompletedJobs: number;
  readonly mediaFailedJobs: number;
  readonly rendererState: Pick<
    ViewportSyncResult,
    'ready' | 'backend' | 'adapter' | 'instanceCount' | 'frameIndex' | 'lastFrameCpuMs'
  >;
  readonly probe: DiagnosticViewportProbe | null;
}

export function createDiagnosticRuntimeSnapshot({
  runtime,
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
}: DiagnosticRuntimeSnapshotInput): DiagnosticRuntimeSnapshot {
  return {
    runtime,
    libraryStatus,
    libraryTotal,
    libraryError,
    scanIssueCount,
    selectedCount,
    mediaHealth: mediaWorkerStatus.health,
    mediaAvailable: mediaWorkerStatus.available,
    mediaActiveJobs: mediaWorkerStatus.activeJobs,
    mediaQueuedJobs: mediaWorkerStatus.queuedJobs,
    mediaCompletedJobs,
    mediaFailedJobs,
    mediaRestartCount: mediaWorkerStatus.restartCount,
    rendererReady: rendererState.ready,
    rendererBackend: rendererState.backend,
    rendererAdapter: rendererState.adapter,
    instanceCount: rendererState.instanceCount,
    frameIndex: rendererState.frameIndex,
    lastFrameCpuMs: rendererState.lastFrameCpuMs,
    probe,
  };
}

export function useDiagnosticRuntimeSnapshot({
  runtime,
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
}: DiagnosticRuntimeSnapshotInput): DiagnosticRuntimeSnapshot {
  return useMemo(
    () =>
      createDiagnosticRuntimeSnapshot({
        runtime,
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
      }),
    [
      libraryError,
      libraryStatus,
      libraryTotal,
      mediaCompletedJobs,
      mediaFailedJobs,
      mediaWorkerStatus,
      probe,
      rendererState,
      runtime,
      scanIssueCount,
      selectedCount,
    ],
  );
}
