import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { MediaWorkerStatusSchema, WorkerEventSchema } from './media';

describe('worker media boundary', () => {
  it('uses a stable failure code without a free-form worker message', () => {
    const event = Schema.decodeUnknownSync(WorkerEventSchema)({
      type: 'jobFailed',
      jobId: '00000000-0000-4000-8000-000000000001',
      retryable: false,
      code: 'sourceIdentityUnavailable',
    });

    expect(event).toEqual({
      type: 'jobFailed',
      jobId: '00000000-0000-4000-8000-000000000001',
      retryable: false,
      code: 'sourceIdentityUnavailable',
    });
    expect(() =>
      Schema.decodeUnknownSync(WorkerEventSchema)({
        type: 'jobFailed',
        jobId: '00000000-0000-4000-8000-000000000001',
        retryable: false,
        message: '/private/library/photo.png',
      }),
    ).toThrow(/code/);
    expect(() =>
      Schema.decodeUnknownSync(WorkerEventSchema)({
        type: 'jobStarted',
        job_id: '00000000-0000-4000-8000-000000000001',
        asset_id: '00000000-0000-4000-8000-000000000002',
      }),
    ).toThrow(/jobId/);
  });

  it('keeps process and filesystem paths out of worker status', () => {
    const status = Schema.decodeUnknownSync(MediaWorkerStatusSchema)({
      available: true,
      processId: 42,
      health: 'ready',
      protocolVersion: 4,
      capabilities: ['decode-preview'],
      maxParallelDecodes: 4,
      queuedJobs: 0,
      activeJobs: 0,
      lastHeartbeatSequence: 3,
      lastHeartbeatUptimeMs: 1_200,
      lastHeartbeatReceivedAtMs: 1_234,
      workerGeneration: 1,
      restartCount: 0,
      nextRestartDelayMs: null,
      leaseSessionId: '00000000-0000-4000-8000-000000000002',
      orphanedLeaseSessionsRemoved: 0,
    });

    expect(status).not.toHaveProperty('executablePath');
    expect(status).not.toHaveProperty('leaseDirectory');
    expect(status).not.toHaveProperty('lastError');
  });
});
