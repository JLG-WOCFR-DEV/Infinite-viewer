import type {
  BrowseAsset,
  LayoutMode,
  MediaWorkerStatus,
  ViewportSyncResult,
  ViewportVisibilitySnapshot,
} from '@infinite-viewer/contracts';
import { useEffect, useMemo, useRef, useState } from 'react';

import {
  cancelMediaJob,
  ingestPreviewIntoViewport,
  loadCachedPreviewIntoViewport,
  pollMediaWorkerEvents,
  readMediaWorkerStatus,
  releaseMediaLease,
  submitPreviewJob,
} from '../services/media-worker-service';
import { readViewportVisibility } from '../services/viewport-service';
import { recordDiagnostic, useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';
import { ACTIVE_MEDIA_WORKER_POLL_MS, nextMediaWorkerPollDelay } from './media-worker-poll-scheduling';
import {
  BROWSE_PREVIEW_EDGE,
  availablePreviewSlots,
  buildPreviewCandidates,
  holdFailedPreviewKey,
  previewKey,
  rearmSubmittedPreviewKeys,
  releaseFailedPreviewKeys,
} from './preview-scheduling';

const VISIBILITY_POLL_INTERVAL_MS = 250;

interface MediaPreviewPipelineOptions {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly layoutMode: LayoutMode;
  readonly inspectActual?: boolean;
  readonly activeItemId: string | null;
  readonly selectedItemIds: ReadonlyArray<string>;
  readonly rendererGeneration: number;
  readonly onViewportSync: (result: ViewportSyncResult) => void;
}

interface PreviewJobDescriptor {
  readonly key: string;
  readonly lod: number;
  readonly assetId: string;
  readonly locationKey: string;
}

const EMPTY_VISIBILITY: ViewportVisibilitySnapshot = {
  visibleItemIds: [],
  overscanItemIds: [],
  sceneRevision: 0,
};

function canSubmit(status: MediaWorkerStatus): boolean {
  return status.available && (status.health === 'ready' || status.health === 'busy');
}

export function useMediaPreviewPipeline({
  assets,
  layoutMode,
  inspectActual = false,
  activeItemId,
  selectedItemIds,
  rendererGeneration,
  onViewportSync,
}: MediaPreviewPipelineOptions): void {
  const workerStatus = useMediaWorkerStore((state) => state.status);
  const setStatus = useMediaWorkerStore((state) => state.setStatus);
  const observeEvent = useMediaWorkerStore((state) => state.observeEvent);
  const clearFailure = useMediaWorkerStore((state) => state.clearFailure);
  const retryGeneration = useMediaWorkerStore((state) => state.retryGeneration);
  const markPreviewCached = useLibraryStore((state) => state.markPreviewCached);
  const setProbe = useDiagnosticLogStore((state) => state.setProbe);
  const submittedKeysRef = useRef(new Set<string>());
  const jobKeysRef = useRef(new Map<string, PreviewJobDescriptor>());
  const activeJobIdsRef = useRef(new Set<string>());
  const failedKeysRef = useRef(new Set<string>());
  const wantedKeysRef = useRef(new Set<string>());
  const assetsRef = useRef(assets);
  const visibilityKeyRef = useRef('');
  const workerGenerationRef = useRef(0);
  const lastEventSequenceRef = useRef<number | null>(null);
  const [visibility, setVisibility] = useState<ViewportVisibilitySnapshot>(EMPTY_VISIBILITY);
  const assetIdentity = useMemo(
    () => assets.map((asset) => `${asset.locationKey}:${asset.assetId}`).join('|'),
    [assets],
  );
  const candidates = useMemo(
    () =>
      buildPreviewCandidates(assets, visibility, layoutMode, activeItemId, selectedItemIds, inspectActual),
    [activeItemId, assets, inspectActual, layoutMode, selectedItemIds, visibility],
  );

  useEffect(() => {
    assetsRef.current = assets;
  }, [assets]);

  useEffect(() => {
    let disposed = false;
    let polling = false;

    const pollVisibility = async () => {
      if (polling || disposed || assets.length === 0) return;
      polling = true;
      try {
        const snapshot = await readViewportVisibility();
        const key = [
          snapshot.sceneRevision > 0 ? 'ready' : 'pending',
          snapshot.visibleItemIds.join(','),
          snapshot.overscanItemIds.join(','),
        ].join('|');
        if (!disposed && key !== visibilityKeyRef.current) {
          visibilityKeyRef.current = key;
          setVisibility(snapshot);
          recordDiagnostic(
            'info',
            'visibility',
            `scène ${snapshot.sceneRevision} · visibles ${snapshot.visibleItemIds.length} · overscan ${snapshot.overscanItemIds.length}`,
          );
        }
      } catch (error: unknown) {
        console.error('Viewport visibility polling failed', error);
      } finally {
        polling = false;
      }
    };

    if (assets.length === 0) {
      visibilityKeyRef.current = '';
      setVisibility(EMPTY_VISIBILITY);
      return () => {
        disposed = true;
      };
    }

    void pollVisibility();
    const interval = window.setInterval(() => void pollVisibility(), VISIBILITY_POLL_INTERVAL_MS);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [assetIdentity, assets.length]);

  useEffect(() => {
    let disposed = false;
    let polling = false;
    let pollTimeout: number | null = null;

    const schedulePoll = (delayMs: number) => {
      if (disposed) return;
      pollTimeout = window.setTimeout(() => void poll(), delayMs);
    };

    const poll = async () => {
      if (polling || disposed) return;
      polling = true;
      let nextDelayMs = ACTIVE_MEDIA_WORKER_POLL_MS;
      try {
        const status = await readMediaWorkerStatus();
        if (!disposed) {
          const generationChanged = status.workerGeneration !== workerGenerationRef.current;
          workerGenerationRef.current = status.workerGeneration;
          if (generationChanged) lastEventSequenceRef.current = null;
          setStatus(status);
          if (generationChanged || !status.available) {
            submittedKeysRef.current.clear();
            jobKeysRef.current.clear();
            activeJobIdsRef.current.clear();
          }
        }

        const events = await pollMediaWorkerEvents();
        nextDelayMs = nextMediaWorkerPollDelay(status, assetsRef.current.length, events.length);
        for (const envelope of events) {
          if (disposed) break;
          if (envelope.workerGeneration !== workerGenerationRef.current) continue;
          const previousSequence = lastEventSequenceRef.current;
          if (previousSequence !== null && envelope.sequence !== previousSequence + 1) {
            submittedKeysRef.current.clear();
            jobKeysRef.current.clear();
            activeJobIdsRef.current.clear();
          }
          lastEventSequenceRef.current = envelope.sequence;
          const event = envelope.event;
          observeEvent(event);
          if (event.type === 'jobStarted') {
            activeJobIdsRef.current.add(event.jobId);
          } else if (event.type === 'jobCancelled' || event.type === 'jobFailed') {
            activeJobIdsRef.current.delete(event.jobId);
            const descriptor = jobKeysRef.current.get(event.jobId);
            if (descriptor && event.type === 'jobCancelled') submittedKeysRef.current.delete(descriptor.key);
            if (descriptor && event.type === 'jobFailed') {
              holdFailedPreviewKey(submittedKeysRef.current, failedKeysRef.current, descriptor.key);
            }
            jobKeysRef.current.delete(event.jobId);
          } else if (event.type === 'jobFinished') {
            activeJobIdsRef.current.delete(event.jobId);
            const descriptor = jobKeysRef.current.get(event.jobId);
            const key = descriptor?.key;
            const lod = descriptor?.lod;
            jobKeysRef.current.delete(event.jobId);
            if (event.result.type === 'preview') {
              if (!key || !wantedKeysRef.current.has(key)) {
                // oxlint-disable-next-line eslint/no-await-in-loop -- Event order and lease lifetime must stay serialized.
                await releaseMediaLease(event.result.lease.leaseId).catch(() => undefined);
                continue;
              }
              const asset = descriptor
                ? assetsRef.current.find(
                    (candidate) =>
                      descriptor.assetId === event.assetId &&
                      candidate.assetId === descriptor.assetId &&
                      candidate.locationKey === descriptor.locationKey,
                  )
                : undefined;
              if (!asset || lod === undefined || key !== previewKey(asset, lod)) {
                if (key) submittedKeysRef.current.delete(key);
                // oxlint-disable-next-line eslint/no-await-in-loop -- Event order and lease lifetime must stay serialized.
                await releaseMediaLease(event.result.lease.leaseId).catch(() => undefined);
                continue;
              }
              try {
                // oxlint-disable-next-line eslint/no-await-in-loop -- Preview ingestion is serialized to respect renderer backpressure.
                const result = await ingestPreviewIntoViewport({
                  assetId: event.assetId,
                  locationKey: asset.locationKey,
                  geometryRevision: asset.geometryRevision,
                  lod,
                  image: event.result.image,
                  lease: event.result.lease,
                });
                if (result.cachePath && lod === BROWSE_PREVIEW_EDGE) {
                  markPreviewCached(asset.locationKey, result.cachePath);
                }
                if (result.cacheWarning) {
                  console.warn('Preview rendered without persistent cache', result.cacheWarning);
                }
                onViewportSync(result.viewport);
              } catch (error: unknown) {
                if (key) submittedKeysRef.current.delete(key);
                console.error('Preview ingestion failed', error);
                // oxlint-disable-next-line eslint/no-await-in-loop -- A failed ingestion must release its lease before the next event.
                await releaseMediaLease(event.result.lease.leaseId).catch(() => undefined);
              }
            } else if (key) {
              submittedKeysRef.current.delete(key);
            }
          }
        }
      } catch (error: unknown) {
        console.error('Media worker polling failed', error);
      } finally {
        polling = false;
        schedulePoll(nextDelayMs);
      }
    };

    void poll();
    return () => {
      disposed = true;
      if (pollTimeout !== null) window.clearTimeout(pollTimeout);
    };
  }, [assets.length, markPreviewCached, observeEvent, onViewportSync, setStatus]);

  useEffect(() => {
    for (const jobId of activeJobIdsRef.current) {
      void cancelMediaJob(jobId);
    }
    submittedKeysRef.current.clear();
    jobKeysRef.current.clear();
    activeJobIdsRef.current.clear();
    failedKeysRef.current.clear();
    wantedKeysRef.current.clear();
    clearFailure();
  }, [assetIdentity, clearFailure]);

  useEffect(() => {
    releaseFailedPreviewKeys(submittedKeysRef.current, failedKeysRef.current);
  }, [retryGeneration]);

  useEffect(() => {
    rearmSubmittedPreviewKeys(submittedKeysRef.current, jobKeysRef.current);
  }, [rendererGeneration]);

  useEffect(() => {
    setProbe({
      sceneRevision: visibility.sceneRevision,
      visibleCount: visibility.visibleItemIds.length,
      overscanCount: visibility.overscanItemIds.length,
      candidateCount: candidates.length,
      assetCount: assets.length,
    });
    if (assets.length > 0 && candidates.length === 0) {
      recordDiagnostic(
        'warn',
        'preview',
        `0 candidat pour ${assets.length} asset(s) (scène ${visibility.sceneRevision}, visibles ${visibility.visibleItemIds.length})`,
      );
    }
  }, [assets.length, candidates.length, setProbe, visibility]);

  useEffect(() => {
    if (!canSubmit(workerStatus)) return undefined;
    let disposed = false;
    const wantedKeys = new Set(candidates.map(({ asset, lod }) => previewKey(asset, lod)));
    wantedKeysRef.current = wantedKeys;

    for (const [jobId, descriptor] of jobKeysRef.current) {
      if (wantedKeys.has(descriptor.key)) continue;
      void cancelMediaJob(jobId);
      jobKeysRef.current.delete(jobId);
      activeJobIdsRef.current.delete(jobId);
      submittedKeysRef.current.delete(descriptor.key);
    }

    if (candidates.length === 0) {
      return () => {
        disposed = true;
      };
    }

    const submitVisibleWindow = async () => {
      let availableSlots = availablePreviewSlots(activeJobIdsRef.current.size);
      if (availableSlots === 0) return;

      for (const { asset, priority, lod } of candidates) {
        if (disposed || availableSlots === 0) break;
        if (asset.missing) continue;
        const key = previewKey(asset, lod);
        if (submittedKeysRef.current.has(key)) continue;
        submittedKeysRef.current.add(key);
        availableSlots -= 1;
        try {
          const relativePath = lod === BROWSE_PREVIEW_EDGE ? asset.previewCachePath : null;
          try {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Candidate work is serialized to enforce the slot budget.
            const result = await loadCachedPreviewIntoViewport({
              assetId: asset.assetId,
              locationKey: asset.locationKey,
              geometryRevision: asset.geometryRevision,
              lod,
              relativePath,
            });
            if (result) {
              onViewportSync(result);
              continue;
            }
          } catch (error: unknown) {
            if (lod === BROWSE_PREVIEW_EDGE && relativePath) {
              markPreviewCached(asset.locationKey, null);
            }
            console.warn(`Cached preview was invalid for ${asset.fileName}; decoding again.`, error);
          }
          // oxlint-disable-next-line eslint/no-await-in-loop -- Submission order encodes viewer priority and backpressure.
          const jobId = await submitPreviewJob({
            assetId: asset.assetId,
            locationKey: asset.locationKey,
            geometryRevision: asset.geometryRevision,
            maxEdge: lod,
            priority,
          });
          jobKeysRef.current.set(jobId, {
            key,
            lod,
            assetId: asset.assetId,
            locationKey: asset.locationKey,
          });
          activeJobIdsRef.current.add(jobId);
        } catch (error: unknown) {
          submittedKeysRef.current.delete(key);
          console.error(`Preview submission failed for ${asset.fileName}`, error);
          if (disposed) break;
        }
      }
    };

    void submitVisibleWindow();
    return () => {
      disposed = true;
    };
  }, [candidates, markPreviewCached, onViewportSync, rendererGeneration, retryGeneration, workerStatus]);

  useEffect(
    () => () => {
      for (const jobId of activeJobIdsRef.current) {
        void cancelMediaJob(jobId);
      }
      wantedKeysRef.current.clear();
    },
    [],
  );
}
