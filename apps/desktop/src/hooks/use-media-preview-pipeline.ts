import type {
  LayoutMode,
  MediaWorkerStatus,
  ViewportSyncResult,
  ViewportVisibilitySnapshot,
} from '@infinite-viewer/contracts';
import { useEffect, useMemo, useRef, useState } from 'react';

import { browseItemId, type BrowseDisplayAsset } from '../browse-display-asset';
import type { DiagnosticLodOrigin, DiagnosticPreviewLod } from '../diagnostics/displayed-preview';
import {
  cancelMediaJob,
  loadCachedPreviewIntoViewport,
  pollMediaWorkerEvents,
  readMediaWorkerStatus,
  submitPreviewJob,
  subscribePreviewCache,
} from '../services/media-worker-service';
import { readViewportVisibility } from '../services/viewport-service';
import { recordDiagnostic, useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';
import { useLibraryStore } from '../stores/use-library-store';
import { useMediaWorkerStore } from '../stores/use-media-worker-store';
import { ACTIVE_MEDIA_WORKER_POLL_MS, nextMediaWorkerPollDelay } from './media-worker-poll-scheduling';
import { applyPreviewCacheNotification } from './preview-cache-notifications';
import {
  BROWSE_PREVIEW_EDGE,
  availablePreviewSlots,
  buildPreviewCandidates,
  holdFailedPreviewKey,
  previewKey,
  rearmSubmittedPreviewKeys,
  releaseFailedPreviewKeys,
  visibilityDisplayTarget,
} from './preview-scheduling';

const VISIBILITY_POLL_INTERVAL_MS = 250;

interface MediaPreviewPipelineOptions {
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
  readonly layoutMode: LayoutMode;
  readonly inspectActual?: boolean;
  readonly photoFilmstripVisible?: boolean;
  /** CSS margin the camera keeps around a fitted photo; drives the screen-sized decode edge. */
  readonly fitMarginCss?: number;
  /** Last Photo navigation sign; drives neighbour prefetch and job cancellation. */
  readonly prefetchDirection?: -1 | 0 | 1;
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
  viewportCssWidth: 0,
  viewportCssHeight: 0,
  dpiScale: 1,
};

function canSubmit(status: MediaWorkerStatus): boolean {
  return status.available && (status.health === 'ready' || status.health === 'busy');
}

function cancelPreviewJob(jobId: string): void {
  void cancelMediaJob(jobId).catch((error: unknown) => console.error('Preview cancellation failed', error));
}

export function useMediaPreviewPipeline({
  assets,
  layoutMode,
  inspectActual = false,
  photoFilmstripVisible = false,
  fitMarginCss,
  prefetchDirection = 0,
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
  const pendingKeysRef = useRef(new Map<string, object>());
  const jobKeysRef = useRef(new Map<string, PreviewJobDescriptor>());
  const activeJobIdsRef = useRef(new Set<string>());
  const failedKeysRef = useRef(new Set<string>());
  const wantedKeysRef = useRef(new Set<string>());
  const lodOriginsRef = useRef(new Map<string, DiagnosticLodOrigin>());
  const assetsRef = useRef(assets);
  const onViewportSyncRef = useRef(onViewportSync);
  const visibilityKeyRef = useRef('');
  const workerGenerationRef = useRef(0);
  const lastEventSequenceRef = useRef<number | null>(null);
  const cacheListenerReadyRef = useRef<Promise<void> | null>(null);
  const wakeWorkerPollRef = useRef<(() => void) | null>(null);
  const [polledVisibility, setVisibility] = useState<{
    readonly identity: string;
    readonly snapshot: ViewportVisibilitySnapshot;
  }>({ identity: '', snapshot: EMPTY_VISIBILITY });
  const [lodEpoch, setLodEpoch] = useState(0);
  const assetIdentity = useMemo(
    () => assets.map((asset) => `${browseItemId(asset)}:${asset.locationKey}:${asset.assetId}`).join('|'),
    [assets],
  );
  const visibility =
    assets.length === 0 || polledVisibility.identity !== assetIdentity
      ? EMPTY_VISIBILITY
      : polledVisibility.snapshot;
  const candidates = useMemo(
    () =>
      buildPreviewCandidates(
        assets,
        visibility,
        layoutMode,
        activeItemId,
        selectedItemIds,
        inspectActual,
        visibilityDisplayTarget(visibility, fitMarginCss),
        prefetchDirection,
        photoFilmstripVisible,
      ),
    [
      activeItemId,
      assets,
      fitMarginCss,
      inspectActual,
      layoutMode,
      prefetchDirection,
      photoFilmstripVisible,
      selectedItemIds,
      visibility,
    ],
  );

  useEffect(() => {
    assetsRef.current = assets;
    onViewportSyncRef.current = onViewportSync;
  }, [assets, onViewportSync]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    cacheListenerReadyRef.current = subscribePreviewCache((notification) => {
      if (!disposed) applyPreviewCacheNotification(notification);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error: unknown) => console.error('Preview cache listener failed', error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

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
          snapshot.viewportCssWidth.toFixed(1),
          snapshot.viewportCssHeight.toFixed(1),
          snapshot.dpiScale.toFixed(2),
        ].join('|');
        if (!disposed && key !== visibilityKeyRef.current) {
          visibilityKeyRef.current = key;
          setVisibility({ identity: assetIdentity, snapshot });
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
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- assetIdentity invalidates visibility polling when the loaded set changes without a length change.
  }, [assetIdentity, assets.length]);

  useEffect(() => {
    let disposed = false;
    let polling = false;
    let pollTimeout: number | null = null;

    const schedulePoll = (delayMs: number) => {
      if (disposed) return;
      pollTimeout = window.setTimeout(() => {
        pollTimeout = null;
        void poll();
      }, delayMs);
    };

    const poll = async () => {
      if (polling || disposed) return;
      polling = true;
      let nextDelayMs = ACTIVE_MEDIA_WORKER_POLL_MS;
      try {
        const status = await readMediaWorkerStatus();
        if (disposed) return;
        const generationChanged = status.workerGeneration !== workerGenerationRef.current;
        workerGenerationRef.current = status.workerGeneration;
        if (generationChanged) lastEventSequenceRef.current = null;
        setStatus(status);
        if (generationChanged || !status.available) {
          submittedKeysRef.current.clear();
          pendingKeysRef.current.clear();
          jobKeysRef.current.clear();
          activeJobIdsRef.current.clear();
        }

        const events = await pollMediaWorkerEvents();
        nextDelayMs = nextMediaWorkerPollDelay(status, assetsRef.current.length, events.length);
        for (const envelope of events) {
          if (disposed) break;
          if (envelope.workerGeneration !== workerGenerationRef.current) continue;
          const previousSequence = lastEventSequenceRef.current;
          if (previousSequence !== null && envelope.sequence !== previousSequence + 1) {
            submittedKeysRef.current.clear();
            pendingKeysRef.current.clear();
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
              lodOriginsRef.current.set(descriptor.key, 'failed');
              setLodEpoch((value) => value + 1);
            }
            jobKeysRef.current.delete(event.jobId);
          } else if (event.type === 'jobFinished') {
            activeJobIdsRef.current.delete(event.jobId);
            const descriptor = jobKeysRef.current.get(event.jobId);
            const key = descriptor?.key;
            jobKeysRef.current.delete(event.jobId);
            if (key) {
              lodOriginsRef.current.set(key, 'decode');
              setLodEpoch((value) => value + 1);
            }
            if (event.result.type === 'preview') {
              // Native dispatcher owns lease verification, ingest, and release.
              continue;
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

    // Native polling drains a queue. Keep its owner across scene changes so an in-flight
    // reply cannot be discarded by a replaced effect; only wake an idle timer instead.
    wakeWorkerPollRef.current = () => {
      if (pollTimeout !== null) window.clearTimeout(pollTimeout);
      pollTimeout = null;
      void poll();
    };
    void poll();
    return () => {
      disposed = true;
      wakeWorkerPollRef.current = null;
      if (pollTimeout !== null) window.clearTimeout(pollTimeout);
    };
  }, [observeEvent, setStatus]);

  useEffect(() => {
    if (assets.length > 0) wakeWorkerPollRef.current?.();
  }, [assets.length]);

  useEffect(() => {
    for (const jobId of activeJobIdsRef.current) {
      cancelPreviewJob(jobId);
    }
    submittedKeysRef.current.clear();
    pendingKeysRef.current.clear();
    jobKeysRef.current.clear();
    activeJobIdsRef.current.clear();
    failedKeysRef.current.clear();
    wantedKeysRef.current.clear();
    clearFailure();
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- assetIdentity cancels outstanding preview jobs when the loaded set is replaced.
  }, [assetIdentity, clearFailure]);

  useEffect(() => {
    releaseFailedPreviewKeys(submittedKeysRef.current, failedKeysRef.current);
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- retryGeneration is the user-driven invalidation that re-enables failed preview keys.
  }, [retryGeneration]);

  useEffect(() => {
    pendingKeysRef.current.clear();
    rearmSubmittedPreviewKeys(submittedKeysRef.current, jobKeysRef.current);
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- rendererGeneration rearms submitted keys after a renderer restart.
  }, [rendererGeneration]);

  useEffect(() => {
    const active = assets.find((asset) => browseItemId(asset) === activeItemId) ?? null;
    const requestedLods: number[] = [];
    const lods: DiagnosticPreviewLod[] = [];
    if (active) {
      for (const candidate of candidates) {
        if (browseItemId(candidate.asset) !== activeItemId) continue;
        requestedLods.push(candidate.lod);
        lods.push({
          lod: candidate.lod,
          origin: lodOriginsRef.current.get(previewKey(active, candidate.lod)) ?? 'pending',
        });
      }
    }
    const previousGpu = useDiagnosticLogStore.getState().probe?.displayed?.gpu ?? null;
    setProbe({
      sceneRevision: visibility.sceneRevision,
      visibleCount: visibility.visibleItemIds.length,
      overscanCount: visibility.overscanItemIds.length,
      candidateCount: candidates.length,
      assetCount: assets.length,
      displayed: active
        ? {
            itemId: browseItemId(active),
            fileName: active.fileName,
            sourceWidth: active.width,
            sourceHeight: active.height,
            requestedLods,
            lods,
            gpu: previousGpu,
          }
        : null,
    });
    if (assets.length > 0 && candidates.length === 0) {
      recordDiagnostic(
        'warn',
        'preview',
        `0 candidat pour ${assets.length} asset(s) (scène ${visibility.sceneRevision}, visibles ${visibility.visibleItemIds.length})`,
      );
    }
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- lodEpoch refreshes diagnostic origins stored in a ref after decode/cache events.
  }, [activeItemId, assets, candidates, lodEpoch, setProbe, visibility]);

  useEffect(() => {
    if (!canSubmit(workerStatus)) return undefined;
    let disposed = false;
    const wantedKeys = new Set(candidates.map(({ asset, lod }) => previewKey(asset, lod)));
    wantedKeysRef.current = wantedKeys;

    for (const key of pendingKeysRef.current.keys()) {
      if (wantedKeys.has(key)) continue;
      pendingKeysRef.current.delete(key);
      submittedKeysRef.current.delete(key);
    }
    for (const [jobId, descriptor] of jobKeysRef.current) {
      if (wantedKeys.has(descriptor.key)) continue;
      cancelPreviewJob(jobId);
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
      // Register before decoding: persistence may finish before the first worker poll.
      await cacheListenerReadyRef.current;
      if (disposed) return;
      let availableSlots = availablePreviewSlots(activeJobIdsRef.current.size + pendingKeysRef.current.size);
      if (availableSlots === 0) return;

      for (const { asset, priority, lod } of candidates) {
        if (disposed || availableSlots === 0) break;
        if (asset.missing) continue;
        const key = previewKey(asset, lod);
        if (submittedKeysRef.current.has(key)) continue;
        // A status refresh may replace this effect while the same request is still wanted.
        // Its token survives that refresh, but never a scene/renderer/worker replacement.
        const attempt = {};
        pendingKeysRef.current.set(key, attempt);
        const isCurrent = () => {
          const currentStatus = useMediaWorkerStore.getState().status;
          return (
            pendingKeysRef.current.get(key) === attempt &&
            wantedKeysRef.current.has(key) &&
            currentStatus.workerGeneration === workerStatus.workerGeneration &&
            canSubmit(currentStatus)
          );
        };
        let completed = false;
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
            if (!isCurrent()) return;
            if (result) {
              completed = true;
              lodOriginsRef.current.set(key, 'cache');
              setLodEpoch((value) => value + 1);
              onViewportSyncRef.current(result);
              continue;
            }
          } catch (error: unknown) {
            if (!isCurrent()) return;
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
          if (!isCurrent()) {
            cancelPreviewJob(jobId);
            return;
          }
          completed = true;
          jobKeysRef.current.set(jobId, {
            key,
            lod,
            assetId: asset.assetId,
            locationKey: asset.locationKey,
          });
          activeJobIdsRef.current.add(jobId);
          lodOriginsRef.current.set(key, 'pending');
          setLodEpoch((value) => value + 1);
        } catch (error: unknown) {
          if (isCurrent()) console.error(`Preview submission failed for ${asset.fileName}`, error);
          if (disposed) break;
        } finally {
          if (pendingKeysRef.current.get(key) === attempt) {
            pendingKeysRef.current.delete(key);
            if (!completed) submittedKeysRef.current.delete(key);
          }
        }
      }
    };

    void submitVisibleWindow();
    return () => {
      disposed = true;
    };
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- rendererGeneration/retryGeneration re-submit the visible window after renderer or decode recovery.
  }, [candidates, markPreviewCached, onViewportSync, rendererGeneration, retryGeneration, workerStatus]);

  useEffect(
    () => () => {
      for (const jobId of activeJobIdsRef.current) {
        cancelPreviewJob(jobId);
      }
      pendingKeysRef.current.clear();
      submittedKeysRef.current.clear();
      jobKeysRef.current.clear();
      activeJobIdsRef.current.clear();
      wantedKeysRef.current.clear();
    },
    [],
  );
}
