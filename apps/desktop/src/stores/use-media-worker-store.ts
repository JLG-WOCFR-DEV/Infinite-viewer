import type { MediaWorkerStatus, WorkerEvent } from '@atlas/contracts';
import { create } from 'zustand';

const INITIAL_STATUS: MediaWorkerStatus = {
  available: false,
  processId: null,
  executablePath: null,
  leaseDirectory: '',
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
  lastError: null,
};

interface MediaWorkerStore {
  readonly status: MediaWorkerStatus;
  readonly completedJobs: number;
  readonly failedJobs: number;
  readonly lastEvent: WorkerEvent | null;
  readonly setStatus: (status: MediaWorkerStatus) => void;
  readonly observeEvent: (event: WorkerEvent) => void;
}

export const useMediaWorkerStore = create<MediaWorkerStore>((set) => ({
  status: INITIAL_STATUS,
  completedJobs: 0,
  failedJobs: 0,
  lastEvent: null,
  setStatus: (status) => set({ status }),
  observeEvent: (event) =>
    set((state) => ({
      lastEvent: event,
      completedJobs: state.completedJobs + (event.type === 'jobFinished' ? 1 : 0),
      failedJobs: state.failedJobs + (event.type === 'jobFailed' ? 1 : 0),
    })),
}));
