import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  loadCachedPreviewIntoViewport,
  pollMediaWorkerEvents,
  readMediaWorkerStatus,
  submitPreviewJob,
} from './media-worker-service';

const workerStatus = {
  available: true,
  processId: 42,
  health: 'ready' as const,
  protocolVersion: 4,
  capabilities: ['decode-preview'],
  maxParallelDecodes: 4,
  queuedJobs: 0,
  activeJobs: 0,
  lastHeartbeatSequence: 3,
  lastHeartbeatUptimeMs: 1200,
  lastHeartbeatReceivedAtMs: 1234,
  workerGeneration: 1,
  restartCount: 0,
  nextRestartDelayMs: null,
  leaseSessionId: 'lease-session',
  orphanedLeaseSessionsRemoved: 0,
};

beforeEach(() => {
  Object.defineProperty(globalThis, 'window', {
    configurable: true,
    value: globalThis,
  });
});

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

describe('media worker IPC service', () => {
  it('passes typed preview arguments through the Tauri invoke boundary', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args: args ?? {} });
      if (command === 'media_worker_submit_preview') return 'job-42';
      return undefined;
    });

    await expect(
      submitPreviewJob({
        assetId: 'asset-1',
        locationKey: '00000000-0000-4000-8000-000000000001',
        geometryRevision: 7,
        maxEdge: 640,
        priority: 'focus',
      }),
    ).resolves.toBe('job-42');
    expect(calls).toEqual([
      {
        command: 'media_worker_submit_preview',
        args: {
          assetId: 'asset-1',
          locationKey: '00000000-0000-4000-8000-000000000001',
          geometryRevision: 7,
          maxEdge: 640,
          priority: 'focus',
        },
      },
    ]);
    await submitPreviewJob({
      assetId: 'asset-1',
      locationKey: '00000000-0000-4000-8000-000000000001',
      geometryRevision: 7,
      maxEdge: 160,
      priority: 'cache',
      destination: 'thumbnail',
    });
    expect(calls[1]).toEqual({
      command: 'media_worker_submit_preview',
      args: {
        assetId: 'asset-1',
        locationKey: '00000000-0000-4000-8000-000000000001',
        geometryRevision: 7,
        maxEdge: 160,
        priority: 'cache',
        destination: 'thumbnail',
      },
    });
  });

  it('decodes status and event polling commands without browser fallbacks', async () => {
    let pollArguments: unknown;
    mockIPC((command, args) => {
      if (command === 'media_worker_status') return workerStatus;
      if (command === 'media_worker_poll_events') {
        pollArguments = args;
        return [];
      }
      return undefined;
    });

    await expect(readMediaWorkerStatus()).resolves.toEqual(workerStatus);
    await expect(pollMediaWorkerEvents(12)).resolves.toEqual([]);
    expect(pollArguments).toEqual({ maxEvents: 12 });
  });

  it('keeps the opaque location capability on cached preview reads', async () => {
    let argumentsSeen: unknown;
    mockIPC((command, args) => {
      if (command === 'viewport_load_cached_preview') {
        argumentsSeen = args;
        return null;
      }
      return undefined;
    });

    await expect(
      loadCachedPreviewIntoViewport({
        assetId: 'asset-1',
        locationKey: '00000000-0000-4000-8000-000000000001',
        geometryRevision: 2,
        lod: 160,
        relativePath: 'aa/bb/preview.rgba',
      }),
    ).resolves.toBeNull();
    expect(argumentsSeen).toEqual({
      assetId: 'asset-1',
      locationKey: '00000000-0000-4000-8000-000000000001',
      geometryRevision: 2,
      lod: 160,
      relativePath: 'aa/bb/preview.rgba',
    });
  });
});
