import type { MediaWorkerStatus } from '@infinite-viewer/contracts';

export const ACTIVE_MEDIA_WORKER_POLL_MS = 350;
export const IDLE_MEDIA_WORKER_POLL_MS = 5_000;

export function nextMediaWorkerPollDelay(
  status: MediaWorkerStatus,
  assetCount: number,
  eventCount: number,
): number {
  const workerIsIdle =
    status.available &&
    status.health === 'ready' &&
    status.queuedJobs === 0 &&
    status.activeJobs === 0 &&
    assetCount === 0 &&
    eventCount === 0;
  return workerIsIdle ? IDLE_MEDIA_WORKER_POLL_MS : ACTIVE_MEDIA_WORKER_POLL_MS;
}
