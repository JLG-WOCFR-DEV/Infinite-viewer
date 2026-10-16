import type {
  BufferLease,
  ImageBufferDescriptor,
  JobPriority,
  MediaWorkerStatus,
  PreviewIngestResult,
  PreviewCacheNotification,
  SequencedWorkerEvent,
  ViewportSyncResult,
} from '@infinite-viewer/contracts';
import { MEDIA_WORKER_COMMANDS, VIEWPORT_COMMANDS } from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { PreviewCacheNotificationSchema, VIEWPORT_EVENTS } from '@infinite-viewer/contracts';
import { Schema } from 'effect';

const decodeCacheNotification = Schema.decodeUnknownSync(PreviewCacheNotificationSchema);

export async function subscribePreviewCache(
  onCached: (notification: PreviewCacheNotification) => void,
): Promise<() => void> {
  if (!hasTauriRuntime()) return () => undefined;
  return listen<unknown>(VIEWPORT_EVENTS.previewCached, ({ payload }) => {
    onCached(decodeCacheNotification(payload));
  });
}

const BROWSER_FALLBACK_STATUS: MediaWorkerStatus = {
  available: false,
  processId: null,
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
  /** Omitted means the historical viewport delivery. */
  destination?: 'viewport' | 'thumbnail';
}): Promise<string> {
  if (!hasTauriRuntime()) {
    throw new Error('Le décodage de previews nécessite l’application Tauri.');
  }
  const args =
    input.destination === undefined || input.destination === 'viewport'
      ? {
          assetId: input.assetId,
          locationKey: input.locationKey,
          geometryRevision: input.geometryRevision,
          maxEdge: input.maxEdge,
          priority: input.priority,
        }
      : input;
  return invoke<string>(MEDIA_WORKER_COMMANDS.submitPreview, args);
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
  locationKey: string;
  geometryRevision: number;
  lod: number;
  image: ImageBufferDescriptor;
  lease: BufferLease;
}): Promise<PreviewIngestResult> {
  if (!hasTauriRuntime()) {
    throw new Error('L’ingestion de previews nécessite l’application Tauri.');
  }
  return invoke<PreviewIngestResult>(VIEWPORT_COMMANDS.ingestPreview, { payload: input });
}

export async function loadCachedPreviewIntoViewport(input: {
  assetId: string;
  locationKey: string;
  geometryRevision: number;
  lod: number;
  relativePath: string | null;
}): Promise<ViewportSyncResult | null> {
  if (!hasTauriRuntime()) {
    throw new Error('Le chargement du cache nécessite l’application Tauri.');
  }
  return invoke<ViewportSyncResult | null>(VIEWPORT_COMMANDS.loadCachedPreview, input);
}
