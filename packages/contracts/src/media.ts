import { Schema } from 'effect';

export const WorkerHealthSchema = Schema.Literals([
  'starting',
  'ready',
  'busy',
  'degraded',
  'crashed',
  'restarting',
  'stopping',
]);
export type WorkerHealth = typeof WorkerHealthSchema.Type;

export const JobPrioritySchema = Schema.Literals([
  'focus',
  'visible',
  'overscan',
  'predicted',
  'cache',
  'metadata',
]);
export type JobPriority = typeof JobPrioritySchema.Type;

export const BufferLeaseSchema = Schema.Struct({
  leaseId: Schema.String,
  byteLen: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  transport: Schema.Literal('file'),
  checksumBlake3: Schema.String,
});
export type BufferLease = typeof BufferLeaseSchema.Type;

export const ImageMetadataSchema = Schema.Struct({
  mediaType: Schema.String,
  sourceWidth: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  sourceHeight: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  displayWidth: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  displayHeight: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  orientation: Schema.Number.check(Schema.isInt(), Schema.isBetween({ minimum: 1, maximum: 8 })),
  byteSize: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  modifiedAtMs: Schema.NullOr(Schema.Number.check(Schema.isInt())),
});
export type ImageMetadata = typeof ImageMetadataSchema.Type;

export const ImageBufferDescriptorSchema = Schema.Struct({
  width: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  height: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  strideBytes: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  pixelFormat: Schema.Literal('rgba8Unorm'),
  colorSpace: Schema.Literal('srgb'),
  contentHash: Schema.String,
});
export type ImageBufferDescriptor = typeof ImageBufferDescriptorSchema.Type;

export const MediaJobResultSchema = Schema.Union([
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
]);
export type MediaJobResult = typeof MediaJobResultSchema.Type;

export const WorkerCapabilitiesSchema = Schema.Struct({
  protocolVersion: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
  capabilities: Schema.Array(Schema.String),
  maxParallelDecodes: Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0)),
});
export type WorkerCapabilities = typeof WorkerCapabilitiesSchema.Type;

export const WorkerFailureCodeSchema = Schema.Literals([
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
]);
export type WorkerFailureCode = typeof WorkerFailureCodeSchema.Type;

export const WorkerProtocolErrorCodeSchema = Schema.Literals(['invalidCommand', 'frameTooLarge', 'inputIo']);

export const WorkerEventSchema = Schema.Union([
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
    sequence: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
    uptimeMs: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
    queuedJobs: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
    activeJobs: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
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
    nonce: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  }),
  Schema.Struct({
    type: Schema.Literal('protocolError'),
    code: WorkerProtocolErrorCodeSchema,
  }),
]);
export type WorkerEvent = typeof WorkerEventSchema.Type;

export const SequencedWorkerEventSchema = Schema.Struct({
  sequence: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  workerGeneration: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  event: WorkerEventSchema,
});
export type SequencedWorkerEvent = typeof SequencedWorkerEventSchema.Type;

export const MediaWorkerStatusSchema = Schema.Struct({
  available: Schema.Boolean,
  processId: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0))),
  health: WorkerHealthSchema,
  protocolVersion: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0))),
  capabilities: Schema.Array(Schema.String),
  maxParallelDecodes: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThan(0))),
  queuedJobs: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  activeJobs: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  lastHeartbeatSequence: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0))),
  lastHeartbeatUptimeMs: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0))),
  lastHeartbeatReceivedAtMs: Schema.NullOr(
    Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  ),
  workerGeneration: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  restartCount: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
  nextRestartDelayMs: Schema.NullOr(Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0))),
  leaseSessionId: Schema.NullOr(Schema.String),
  orphanedLeaseSessionsRemoved: Schema.Number.check(Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)),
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
