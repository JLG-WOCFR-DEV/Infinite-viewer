import type {
  BrowseAsset,
  JobPriority,
  LayoutMode,
  ViewportVisibilitySnapshot,
} from '@infinite-viewer/contracts';

export const BROWSE_PREVIEW_EDGE = 160;
export const FOCUS_PREVIEW_EDGE = 640;
export const INSPECT_PREVIEW_EDGE = 1_280;
export const PHOTO_DETAIL_EDGE = 4_096;
export const FALLBACK_PREVIEW_WINDOW = 96;
export const FALLBACK_VISIBLE_WINDOW = 32;
export const MAX_ACTIVE_PREVIEW_JOBS = 24;

export interface PreviewCandidate {
  readonly asset: BrowseAsset;
  readonly priority: JobPriority;
  readonly lod: number;
}

export function previewKey(asset: BrowseAsset, lod = BROWSE_PREVIEW_EDGE): string {
  return `${asset.locationKey}:${asset.assetId}:${asset.geometryRevision}:${lod.toString()}`;
}

export function isVectorMediaType(mediaType: string): boolean {
  return mediaType === 'image/svg+xml';
}

export function inspectPreviewEdge(asset: BrowseAsset, inspectActual = false): number {
  if (inspectActual || isVectorMediaType(asset.mediaType)) return PHOTO_DETAIL_EDGE;
  const longEdge = Math.max(asset.width ?? 0, asset.height ?? 0);
  if (longEdge <= 0) return INSPECT_PREVIEW_EDGE;
  return Math.min(Math.max(longEdge, FOCUS_PREVIEW_EDGE), INSPECT_PREVIEW_EDGE);
}

export function buildPreviewCandidates(
  assets: ReadonlyArray<BrowseAsset>,
  visibility: ViewportVisibilitySnapshot,
  layoutMode: LayoutMode = 'grid',
  activeItemId: string | null = null,
  selectedItemIds: ReadonlyArray<string> = [],
  inspectActual = false,
): ReadonlyArray<PreviewCandidate> {
  if (assets.length === 0) return [];
  if (layoutMode === 'focus') {
    const active = assets.find((asset) => asset.locationKey === activeItemId);
    if (!active) return [];
    // Both active LODs are Focus. The worker pops older Focus jobs first, so 160
    // must be enqueued before 4096. A 640 Focus job would otherwise starve 4096.
    const result: PreviewCandidate[] = inspectActual
      ? [{ asset: active, priority: 'focus', lod: PHOTO_DETAIL_EDGE }]
      : [
          { asset: active, priority: 'focus', lod: BROWSE_PREVIEW_EDGE },
          { asset: active, priority: 'focus', lod: PHOTO_DETAIL_EDGE },
        ];
    const assetsByLayoutIndex = new Map(assets.map((asset) => [asset.layoutIndex, asset]));
    for (const layoutIndex of [active.layoutIndex - 1, active.layoutIndex + 1]) {
      const neighbor = assetsByLayoutIndex.get(layoutIndex);
      if (!neighbor) continue;
      result.push(
        { asset: neighbor, priority: 'predicted', lod: BROWSE_PREVIEW_EDGE },
        { asset: neighbor, priority: 'predicted', lod: FOCUS_PREVIEW_EDGE },
      );
    }
    return result;
  }
  if (layoutMode === 'compare') {
    const selected = new Set(selectedItemIds);
    return assets
      .filter((asset) => selected.has(asset.locationKey))
      .slice(0, 6)
      .flatMap((asset) => [
        { asset, priority: 'visible' as const, lod: BROWSE_PREVIEW_EDGE },
        { asset, priority: 'focus' as const, lod: FOCUS_PREVIEW_EDGE },
      ]);
  }

  if (visibility.sceneRevision === 0) {
    return assets.slice(0, FALLBACK_PREVIEW_WINDOW).map((asset, index) => ({
      asset,
      priority: index < FALLBACK_VISIBLE_WINDOW ? 'visible' : 'overscan',
      lod: BROWSE_PREVIEW_EDGE,
    }));
  }

  const assetsByItemId = new Map(assets.map((asset) => [asset.locationKey, asset]));
  const seen = new Set<string>();
  const result: PreviewCandidate[] = [];
  appendCandidates(result, seen, assetsByItemId, visibility.visibleItemIds, 'visible');
  appendCandidates(result, seen, assetsByItemId, visibility.overscanItemIds, 'overscan');
  return result;
}

export function availablePreviewSlots(activeJobs: number): number {
  return Math.max(MAX_ACTIVE_PREVIEW_JOBS - Math.max(activeJobs, 0), 0);
}

export function holdFailedPreviewKey(submittedKeys: Set<string>, failedKeys: Set<string>, key: string): void {
  submittedKeys.add(key);
  failedKeys.add(key);
}

export function releaseFailedPreviewKeys(submittedKeys: Set<string>, failedKeys: Set<string>): void {
  for (const key of failedKeys) submittedKeys.delete(key);
  failedKeys.clear();
}

export function rearmSubmittedPreviewKeys(
  submittedKeys: Set<string>,
  activeJobs: ReadonlyMap<string, { readonly key: string }>,
): void {
  submittedKeys.clear();
  for (const { key } of activeJobs.values()) submittedKeys.add(key);
}

function appendCandidates(
  target: PreviewCandidate[],
  seen: Set<string>,
  assetsByItemId: ReadonlyMap<string, BrowseAsset>,
  itemIds: ReadonlyArray<string>,
  priority: PreviewCandidate['priority'],
): void {
  for (const itemId of itemIds) {
    if (seen.has(itemId)) continue;
    const asset = assetsByItemId.get(itemId);
    if (!asset) continue;
    seen.add(itemId);
    target.push({ asset, priority, lod: BROWSE_PREVIEW_EDGE });
  }
}
