import type {
  BufferLease,
  ImageBufferDescriptor,
  JobPriority,
  MediaWorkerStatus,
  PreviewIngestResult,
  SequencedWorkerEvent,
  ViewportSyncResult,
} from '@atlas/contracts';
import { MEDIA_WORKER_COMMANDS, VIEWPORT_COMMANDS } from '@atlas/contracts';
import { invoke } from '@tauri-apps/api/core';

const BROWSER_FALLBACK_STATUS: MediaWorkerStatus = {
  available: false,
  processId: null,
  executablePath: null,
  leaseDirectory: '',
  health: 'crashed',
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
  lastError: 'Le worker média nécessite l’application Tauri.',
};

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

export async function readMediaWorkerStatus(): Promise<MediaWorkerStatus> {
  if (!hasTauriRuntime()) {
    return BROWSER_FALLBACK_STATUS;
  }
  return invoke<MediaWorkerStatus>(MEDIA_WORKER_COMMANDS.status);
}

export async function pollMediaWorkerEvents(maxEvents = 256): Promise<ReadonlyArray<SequencedWorkerEvent>> {
  if (!hasTauriRuntime()) {
    return [];
  }
  return invoke<ReadonlyArray<SequencedWorkerEvent>>(MEDIA_WORKER_COMMANDS.pollEvents, {
    maxEvents,
  });
}

export async function submitPreviewJob(input: {
  assetId: string;
  locationKey: string;
  geometryRevision: number;
  maxEdge: number;
  priority: JobPriority;
}): Promise<string> {
  if (!hasTauriRuntime()) {
    throw new Error('Le décodage de previews nécessite l’application Tauri.');
  }
  return invoke<string>(MEDIA_WORKER_COMMANDS.submitPreview, input);
}

export async function cancelMediaJob(jobId: string): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(MEDIA_WORKER_COMMANDS.cancel, { jobId });
}

export async function releaseMediaLease(leaseId: string): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(MEDIA_WORKER_COMMANDS.releaseLease, { leaseId });
}

export async function restartMediaWorker(): Promise<MediaWorkerStatus> {
  if (!hasTauriRuntime()) {
    return BROWSER_FALLBACK_STATUS;
  }
  return invoke<MediaWorkerStatus>(MEDIA_WORKER_COMMANDS.restart);
}

export async function ingestPreviewIntoViewport(input: {
  assetId: string;
  geometryRevision: number;
  lod: number;
  image: ImageBufferDescriptor;
  lease: BufferLease;
}): Promise<PreviewIngestResult> {
  if (!hasTauriRuntime()) {
    throw new Error('L’ingestion de previews nécessite l’application Tauri.');
  }
  return invoke<PreviewIngestResult>(VIEWPORT_COMMANDS.ingestPreview, input);
}

export async function loadCachedPreviewIntoViewport(input: {
  assetId: string;
  geometryRevision: number;
  lod: number;
  relativePath: string | null;
}): Promise<ViewportSyncResult | null> {
  if (!hasTauriRuntime()) {
    throw new Error('Le chargement du cache nécessite l’application Tauri.');
  }
  return invoke<ViewportSyncResult | null>(VIEWPORT_COMMANDS.loadCachedPreview, input);
}
