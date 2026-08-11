import { Schema } from 'effect';

export const WorkerHealthSchema = Schema.Literal(
  'starting',
  'ready',
  'busy',
  'degraded',
  'crashed',
  'restarting',
  'stopping',
);
export type WorkerHealth = typeof WorkerHealthSchema.Type;

export const JobPrioritySchema = Schema.Literal(
  'focus',
  'visible',
  'overscan',
  'predicted',
  'cache',
  'metadata',
);
export type JobPriority = typeof JobPrioritySchema.Type;

export const BufferLeaseSchema = Schema.Struct({
  leaseId: Schema.String,
  byteLen: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  transport: Schema.Literal('file'),
  checksumBlake3: Schema.String,
});
export type BufferLease = typeof BufferLeaseSchema.Type;

export const ImageMetadataSchema = Schema.Struct({
  mediaType: Schema.String,
  sourceWidth: Schema.Number.pipe(Schema.int(), Schema.positive()),
  sourceHeight: Schema.Number.pipe(Schema.int(), Schema.positive()),
  displayWidth: Schema.Number.pipe(Schema.int(), Schema.positive()),
  displayHeight: Schema.Number.pipe(Schema.int(), Schema.positive()),
  orientation: Schema.Number.pipe(Schema.int(), Schema.between(1, 8)),
  byteSize: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  modifiedAtMs: Schema.NullOr(Schema.Number.pipe(Schema.int())),
});
export type ImageMetadata = typeof ImageMetadataSchema.Type;

export const ImageBufferDescriptorSchema = Schema.Struct({
  width: Schema.Number.pipe(Schema.int(), Schema.positive()),
  height: Schema.Number.pipe(Schema.int(), Schema.positive()),
  strideBytes: Schema.Number.pipe(Schema.int(), Schema.positive()),
  pixelFormat: Schema.Literal('rgba8Unorm'),
  colorSpace: Schema.Literal('srgb'),
  contentHash: Schema.String,
});
export type ImageBufferDescriptor = typeof ImageBufferDescriptorSchema.Type;

export const MediaJobResultSchema = Schema.Union(
  Schema.Struct({
    type: Schema.Literal('metadata'),
    metadata: ImageMetadataSchema,
  }),
  Schema.Struct({
    type: Schema.Literal('preview'),
    metadata: ImageMetadataSchema,
    image: ImageBufferDescriptorSchema,
    lease: BufferLeaseSchema,
  }),
);
export type MediaJobResult = typeof MediaJobResultSchema.Type;

export const WorkerCapabilitiesSchema = Schema.Struct({
  protocolVersion: Schema.Number.pipe(Schema.int(), Schema.positive()),
  capabilities: Schema.Array(Schema.String),
  maxParallelDecodes: Schema.Number.pipe(Schema.int(), Schema.positive()),
});
export type WorkerCapabilities = typeof WorkerCapabilitiesSchema.Type;

export const WorkerFailureCodeSchema = Schema.Literal(
  'queueFull',
  'sourceMissing',
  'sourceDenied',
  'sourceChanged',
  'sourceIdentityUnavailable',
  'sourceNotRegular',
  'sourceLimitExceeded',
  'unsupportedFormat',
  'decodeFailed',
  'io',
  'invalidRequest',
);
export type WorkerFailureCode = typeof WorkerFailureCodeSchema.Type;

export const WorkerProtocolErrorCodeSchema = Schema.Literal('invalidCommand', 'frameTooLarge', 'inputIo');

export const WorkerEventSchema = Schema.Union(
  Schema.Struct({
    type: Schema.Literal('hello'),
    health: WorkerHealthSchema,
    capabilities: WorkerCapabilitiesSchema,
  }),
  Schema.Struct({
    type: Schema.Literal('healthChanged'),
    health: WorkerHealthSchema,
  }),
  Schema.Struct({
    type: Schema.Literal('heartbeat'),
    sequence: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
    uptimeMs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
    queuedJobs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
    activeJobs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  }),
  Schema.Struct({
    type: Schema.Literal('jobStarted'),
    jobId: Schema.String,
    assetId: Schema.String,
  }),
  Schema.Struct({
    type: Schema.Literal('jobFinished'),
    jobId: Schema.String,
    assetId: Schema.String,
    result: MediaJobResultSchema,
  }),
  Schema.Struct({
    type: Schema.Literal('jobCancelled'),
    jobId: Schema.String,
  }),
  Schema.Struct({
    type: Schema.Literal('jobFailed'),
    jobId: Schema.String,
    retryable: Schema.Boolean,
    code: WorkerFailureCodeSchema,
  }),
  Schema.Struct({
    type: Schema.Literal('leaseReleased'),
    leaseId: Schema.String,
  }),
  Schema.Struct({
    type: Schema.Literal('pong'),
    nonce: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  }),
  Schema.Struct({
    type: Schema.Literal('protocolError'),
    code: WorkerProtocolErrorCodeSchema,
  }),
);
export type WorkerEvent = typeof WorkerEventSchema.Type;

export const SequencedWorkerEventSchema = Schema.Struct({
  sequence: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  workerGeneration: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  event: WorkerEventSchema,
});
export type SequencedWorkerEvent = typeof SequencedWorkerEventSchema.Type;

export const MediaWorkerStatusSchema = Schema.Struct({
  available: Schema.Boolean,
  processId: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  health: WorkerHealthSchema,
  protocolVersion: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  capabilities: Schema.Array(Schema.String),
  maxParallelDecodes: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.positive())),
  queuedJobs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  activeJobs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  lastHeartbeatSequence: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  lastHeartbeatUptimeMs: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  lastHeartbeatReceivedAtMs: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  workerGeneration: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  restartCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  nextRestartDelayMs: Schema.NullOr(Schema.Number.pipe(Schema.int(), Schema.nonNegative())),
  leaseSessionId: Schema.NullOr(Schema.String),
  orphanedLeaseSessionsRemoved: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type MediaWorkerStatus = typeof MediaWorkerStatusSchema.Type;

export const MEDIA_WORKER_COMMANDS = {
  status: 'media_worker_status',
  pollEvents: 'media_worker_poll_events',
  submitPreview: 'media_worker_submit_preview',
  cancel: 'media_worker_cancel',
  releaseLease: 'media_worker_release_lease',
  restart: 'media_worker_restart',
} as const;
