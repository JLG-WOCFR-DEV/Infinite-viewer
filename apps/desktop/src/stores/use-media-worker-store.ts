import type { MediaWorkerStatus, WorkerEvent, WorkerFailureCode } from '@infinite-viewer/contracts';
import { create } from 'zustand';

import { recordDiagnostic } from './use-diagnostic-log-store';

const INITIAL_STATUS: MediaWorkerStatus = {
  available: false,
  processId: null,
  health: 'starting',
  protocolVersion: null,
  capabilities: [],
  maxParallelDecodes: null,
  queuedJobs: 0,
  activeJobs: 0,
  lastHeartbeatSequence: null,
  lastHeartbeatUptimeMs: null,
  lastHeartbeatReceivedAtMs: null,
  workerGeneration: 0,
  restartCount: 0,
  nextRestartDelayMs: null,
  leaseSessionId: null,
  orphanedLeaseSessionsRemoved: 0,
};

interface MediaWorkerStore {
  readonly status: MediaWorkerStatus;
  readonly completedJobs: number;
  readonly failedJobs: number;
  readonly lastEvent: WorkerEvent | null;
  readonly lastFailure: MediaWorkerFailure | null;
  readonly retryGeneration: number;
  readonly setStatus: (status: MediaWorkerStatus) => void;
  readonly observeEvent: (event: WorkerEvent) => void;
  readonly clearFailure: () => void;
  readonly retryFailedPreviews: () => void;
}

export interface MediaWorkerFailure {
  readonly code: WorkerFailureCode;
  readonly retryable: boolean;
}

export const useMediaWorkerStore = create<MediaWorkerStore>((set) => ({
  status: INITIAL_STATUS,
  completedJobs: 0,
  failedJobs: 0,
  lastEvent: null,
  lastFailure: null,
  retryGeneration: 0,
  setStatus: (status) => {
    if (status.health === 'crashed' || status.health === 'degraded') {
      recordDiagnostic(
        'error',
        'media-worker',
        `Santé ${status.health} · file ${status.queuedJobs} · actifs ${status.activeJobs} · relances ${status.restartCount}`,
      );
    }
    set({ status });
  },
  observeEvent: (event) =>
    set((state) => {
      if (event.type === 'jobFailed') {
        recordDiagnostic(
          'error',
          'media-worker',
          `Job ${event.jobId} échoué (${event.code}${event.retryable ? ', réessayable' : ''})`,
        );
      }
      return {
        lastEvent: event,
        completedJobs: state.completedJobs + (event.type === 'jobFinished' ? 1 : 0),
        failedJobs: state.failedJobs + (event.type === 'jobFailed' ? 1 : 0),
        lastFailure:
          event.type === 'jobFailed' ? { code: event.code, retryable: event.retryable } : state.lastFailure,
      };
    }),
  clearFailure: () => set({ lastFailure: null }),
  retryFailedPreviews: () =>
    set((state) => ({
      lastFailure: null,
      retryGeneration: state.retryGeneration + 1,
    })),
}));
