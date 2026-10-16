import type { BrowseAsset } from '@infinite-viewer/contracts';

import { BROWSE_PREVIEW_EDGE, previewKey } from './hooks/preview-scheduling';
import { LIBRARY_SEARCH_LIMIT } from './hooks/use-library-search';

export interface SearchThumbnailJob {
  readonly key: string;
}

/** Visible results that still need a 160-pixel preview, skipping work already requested. */
export function planSearchThumbnails(input: {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly visibleLocationKeys: ReadonlySet<string>;
  readonly submittedKeys: ReadonlySet<string>;
  readonly slots: number;
}): BrowseAsset[] {
  if (input.slots <= 0) return [];
  const planned: BrowseAsset[] = [];
  for (const asset of input.assets) {
    if (planned.length >= input.slots) break;
    if (!input.visibleLocationKeys.has(asset.locationKey)) continue;
    if (asset.previewCachePath) continue;
    const key = previewKey(asset, BROWSE_PREVIEW_EDGE);
    if (input.submittedKeys.has(key)) continue;
    planned.push(asset);
  }
  return planned;
}

/** Jobs whose asset is no longer a visible result waiting for a thumbnail. */
export function searchThumbnailJobsToCancel(
  jobs: ReadonlyMap<string, SearchThumbnailJob>,
  wantedKeys: ReadonlySet<string>,
): string[] {
  const jobIds: string[] = [];
  for (const [jobId, job] of jobs) {
    if (!wantedKeys.has(job.key)) jobIds.push(jobId);
  }
  return jobIds;
}

export function wantedSearchThumbnailKeys(
  assets: ReadonlyArray<BrowseAsset>,
  visibleLocationKeys: ReadonlySet<string>,
): Set<string> {
  const wanted = new Set<string>();
  for (const asset of assets) {
    if (!visibleLocationKeys.has(asset.locationKey) || asset.previewCachePath) continue;
    wanted.add(previewKey(asset, BROWSE_PREVIEW_EDGE));
  }
  return wanted;
}

/** Shown when the page is full and more matches exist. */
export function librarySearchCapLabel(
  shown: number,
  total: number,
  limit = LIBRARY_SEARCH_LIMIT,
): string | null {
  if (shown < limit || total <= shown) return null;
  return `${shown.toString()} sur ${total.toString()}, affinez la recherche`;
}
