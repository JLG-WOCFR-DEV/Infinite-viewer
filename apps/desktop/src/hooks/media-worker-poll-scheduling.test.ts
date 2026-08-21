import type { MediaWorkerStatus } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  ACTIVE_MEDIA_WORKER_POLL_MS,
  IDLE_MEDIA_WORKER_POLL_MS,
  nextMediaWorkerPollDelay,
} from './media-worker-poll-scheduling';

const readyStatus: MediaWorkerStatus = {
  available: true,
  processId: 42,
  health: 'ready',
  protocolVersion: 4,
  capabilities: ['preview'],
  maxParallelDecodes: 2,
  queuedJobs: 0,
  activeJobs: 0,
  lastHeartbeatSequence: 1,
  lastHeartbeatUptimeMs: 1_000,
  lastHeartbeatReceivedAtMs: 1_000,
  workerGeneration: 1,
  restartCount: 0,
  nextRestartDelayMs: null,
  leaseSessionId: 'lease-session',
  orphanedLeaseSessionsRemoved: 0,
};

describe('media worker poll scheduling', () => {
  it('backs off only after the ready worker, asset set and event queue are all idle', () => {
    expect(nextMediaWorkerPollDelay(readyStatus, 0, 0)).toBe(IDLE_MEDIA_WORKER_POLL_MS);
  });

  it.each([
    ['an asset is loaded', readyStatus, 1, 0],
    ['an event was observed', readyStatus, 0, 1],
    ['a job is queued', { ...readyStatus, queuedJobs: 1 }, 0, 0],
    ['a job is active', { ...readyStatus, activeJobs: 1 }, 0, 0],
    ['the worker is unavailable', { ...readyStatus, available: false }, 0, 0],
    ['the worker is recovering', { ...readyStatus, health: 'restarting' as const }, 0, 0],
  ])('keeps the active cadence while %s', (_label, status, assetCount, eventCount) => {
    expect(nextMediaWorkerPollDelay(status, assetCount, eventCount)).toBe(
      ACTIVE_MEDIA_WORKER_POLL_MS,
    );
  });
});
