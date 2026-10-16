import type { BrowseAsset } from '@infinite-viewer/contracts';
import { useEffect, useRef, type RefObject } from 'react';

import {
  planSearchThumbnails,
  searchThumbnailJobsToCancel,
  wantedSearchThumbnailKeys,
  type SearchThumbnailJob,
} from '../search-thumbnails';
import { cancelMediaJob, readMediaWorkerStatus, submitPreviewJob } from '../services/media-worker-service';
import { BROWSE_PREVIEW_EDGE, availablePreviewSlots, previewKey } from './preview-scheduling';

/** Asks the existing worker for LOD 160 thumbnails of the rows currently on screen. */
export function useSearchThumbnails(
  assets: ReadonlyArray<BrowseAsset>,
  listRef: RefObject<HTMLElement | null>,
  enabled: boolean,
): void {
  const visibleRef = useRef<ReadonlySet<string>>(new Set());
  const jobsRef = useRef(new Map<string, SearchThumbnailJob>());
  const submittedRef = useRef(new Set<string>());
  const assetsRef = useRef(assets);
  const rowIdentity = assets.map((asset) => asset.locationKey).join('\u0000');

  useEffect(() => {
    assetsRef.current = assets;
  }, [assets]);

  useEffect(() => {
    if (!enabled) {
      for (const jobId of jobsRef.current.keys()) void cancelMediaJob(jobId);
      jobsRef.current.clear();
      submittedRef.current.clear();
      visibleRef.current = new Set();
      return undefined;
    }
    const root = listRef.current;
    if (!root || rowIdentity.length === 0) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        const next = new Set(visibleRef.current);
        let changed = false;
        for (const entry of entries) {
          const locationKey =
            entry.target instanceof HTMLElement ? entry.target.dataset['searchLocation'] : undefined;
          if (!locationKey) continue;
          if (entry.isIntersecting) {
            if (!next.has(locationKey)) {
              next.add(locationKey);
              changed = true;
            }
          } else if (next.delete(locationKey)) {
            changed = true;
          }
        }
        if (!changed) return;
        visibleRef.current = next;
        void refreshSearchThumbnails(assetsRef.current, next, jobsRef.current, submittedRef.current);
      },
      { root, threshold: 0.15 },
    );
    for (const element of root.querySelectorAll<HTMLElement>('[data-search-location]'))
      observer.observe(element);
    return () => observer.disconnect();
  }, [enabled, listRef, rowIdentity]);

  useEffect(() => {
    if (!enabled) return undefined;
    let disposed = false;
    void refreshSearchThumbnails(
      assets,
      visibleRef.current,
      jobsRef.current,
      submittedRef.current,
      () => disposed,
    );
    return () => {
      disposed = true;
    };
  }, [assets, enabled]);

  useEffect(
    () => () => {
      for (const jobId of jobsRef.current.keys()) void cancelMediaJob(jobId);
      jobsRef.current.clear();
      submittedRef.current.clear();
    },
    [],
  );
}

async function refreshSearchThumbnails(
  assets: ReadonlyArray<BrowseAsset>,
  visibleLocationKeys: ReadonlySet<string>,
  jobs: Map<string, SearchThumbnailJob>,
  submittedKeys: Set<string>,
  disposed: () => boolean = () => false,
): Promise<void> {
  const wanted = wantedSearchThumbnailKeys(assets, visibleLocationKeys);
  for (const jobId of searchThumbnailJobsToCancel(jobs, wanted)) {
    void cancelMediaJob(jobId);
    const job = jobs.get(jobId);
    jobs.delete(jobId);
    if (job) submittedKeys.delete(job.key);
  }
  if (disposed() || wanted.size === 0) return;
  const status = await readMediaWorkerStatus();
  if (disposed() || !status.available) return;
  const slots = availablePreviewSlots(Math.max(jobs.size, status.activeJobs + status.queuedJobs));
  const planned = planSearchThumbnails({ assets, visibleLocationKeys, submittedKeys, slots });
  for (const asset of planned) {
    if (disposed()) return;
    const key = previewKey(asset, BROWSE_PREVIEW_EDGE);
    if (submittedKeys.has(key)) continue;
    submittedKeys.add(key);
    try {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Slot checks stay serial so one failure does not oversubscribe the worker.
      const jobId = await submitPreviewJob({
        assetId: asset.assetId,
        locationKey: asset.locationKey,
        geometryRevision: asset.geometryRevision,
        maxEdge: BROWSE_PREVIEW_EDGE,
        priority: 'cache',
        destination: 'thumbnail',
      });
      if (disposed() || !wantedSearchThumbnailKeys(assets, visibleLocationKeys).has(key)) {
        void cancelMediaJob(jobId);
        submittedKeys.delete(key);
        continue;
      }
      jobs.set(jobId, { key });
    } catch (error: unknown) {
      submittedKeys.delete(key);
      console.error(`Search thumbnail submission failed for ${asset.fileName}`, error);
    }
  }
}
