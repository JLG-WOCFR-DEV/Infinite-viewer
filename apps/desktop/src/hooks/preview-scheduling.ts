import type {
  BrowseAsset,
  JobPriority,
  LayoutMode,
  ViewportVisibilitySnapshot,
} from '@infinite-viewer/contracts';
import { browseItemId, type BrowseDisplayAsset } from '../browse-display-asset';
import { PHOTO_FILMSTRIP_RADIUS } from '../photo-filmstrip-model';

/** Must match `FOCUS_FIT_MARGIN_CSS` in `@infinite-viewer/contracts`. */
const DEFAULT_FIT_MARGIN_CSS = 16;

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

export interface FocusDisplayTarget {
  readonly cssWidth: number;
  readonly cssHeight: number;
  readonly dpiScale: number;
  /** CSS margin Ajuster keeps on each side; must match the camera fit policy. */
  readonly fitMarginCss: number;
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

export function visibilityDisplayTarget(
  visibility: ViewportVisibilitySnapshot,
  fitMarginCss: number = DEFAULT_FIT_MARGIN_CSS,
): FocusDisplayTarget | null {
  if (visibility.viewportCssWidth <= 0 || visibility.viewportCssHeight <= 0) return null;
  return {
    cssWidth: visibility.viewportCssWidth,
    cssHeight: visibility.viewportCssHeight,
    dpiScale: visibility.dpiScale,
    fitMarginCss,
  };
}

export function focusFitDisplayLod(asset: BrowseAsset, target: FocusDisplayTarget | null): number | null {
  if (target === null || target.cssWidth <= 0 || target.cssHeight <= 0) return null;
  const dpi = Math.max(target.dpiScale, 0.25);
  const margin = Math.max(target.fitMarginCss ?? DEFAULT_FIT_MARGIN_CSS, 0) * 2;
  const availableWidth = Math.max(target.cssWidth - margin, 1);
  const availableHeight = Math.max(target.cssHeight - margin, 1);
  const displayed = displayedSourceSize(asset);
  if (displayed === null) {
    return Math.min(
      PHOTO_DETAIL_EDGE,
      Math.max(1, Math.ceil(Math.max(availableWidth, availableHeight) * dpi)),
    );
  }
  const scale = Math.min(availableWidth / displayed.width, availableHeight / displayed.height);
  const physical = Math.ceil(Math.max(displayed.width, displayed.height) * scale * dpi);
  return Math.min(PHOTO_DETAIL_EDGE, Math.max(displayed.width, displayed.height), Math.max(1, physical));
}

export function focusActiveLods(
  asset: BrowseAsset,
  inspectActual: boolean,
  target: FocusDisplayTarget | null,
): ReadonlyArray<number> {
  if (inspectActual || isVectorMediaType(asset.mediaType)) return [PHOTO_DETAIL_EDGE];
  const detail = focusFitDisplayLod(asset, target);
  if (detail === null || detail <= BROWSE_PREVIEW_EDGE) return [BROWSE_PREVIEW_EDGE];
  return [BROWSE_PREVIEW_EDGE, detail];
}

/** Last Photo navigation: +1 next, −1 previous, 0 after open or a jump to an end. */
export type PrefetchDirection = -1 | 0 | 1;

/**
 * Neighbours to warm in Photo. Travel direction gets three cheap 160 px jobs plus a 640 px
 * job on the immediate next photo; the opposite side keeps one 160 px backtrack only.
 */
export type NeighborWarmth = 'screen' | 'preview' | 'browse';

export function focusNeighborSteps(direction: PrefetchDirection): ReadonlyArray<{
  readonly delta: number;
  readonly warmth: NeighborWarmth;
}> {
  if (direction > 0) {
    return [
      { delta: 1, warmth: 'screen' },
      { delta: 2, warmth: 'browse' },
      { delta: 3, warmth: 'browse' },
      { delta: -1, warmth: 'browse' },
    ];
  }
  if (direction < 0) {
    return [
      { delta: -1, warmth: 'screen' },
      { delta: -2, warmth: 'browse' },
      { delta: -3, warmth: 'browse' },
      { delta: 1, warmth: 'browse' },
    ];
  }
  return [
    { delta: -1, warmth: 'preview' },
    { delta: 1, warmth: 'preview' },
  ];
}

/** Travel direction: one screen-sized buffer. Idle Photo: cheap 640. Farther neighbours: 160 only. */
export function focusNeighborLods(
  warmth: NeighborWarmth,
  neighbor: BrowseAsset,
  display: FocusDisplayTarget | null,
): ReadonlyArray<number> {
  if (warmth === 'browse') return [BROWSE_PREVIEW_EDGE];
  if (warmth === 'preview') return [BROWSE_PREVIEW_EDGE, FOCUS_PREVIEW_EDGE];
  const screen = focusFitDisplayLod(neighbor, display);
  if (screen !== null && screen > BROWSE_PREVIEW_EDGE) {
    return [BROWSE_PREVIEW_EDGE, screen];
  }
  return [BROWSE_PREVIEW_EDGE, FOCUS_PREVIEW_EDGE];
}

export function buildPreviewCandidates(
  assets: ReadonlyArray<BrowseDisplayAsset>,
  visibility: ViewportVisibilitySnapshot,
  layoutMode: LayoutMode = 'grid',
  activeItemId: string | null = null,
  selectedItemIds: ReadonlyArray<string> = [],
  inspectActual = false,
  display: FocusDisplayTarget | null = null,
  prefetchDirection: PrefetchDirection = 0,
  photoFilmstripVisible = false,
): ReadonlyArray<PreviewCandidate> {
  if (assets.length === 0) return [];
  if (layoutMode === 'focus') {
    const active = assets.find((asset) => browseItemId(asset) === activeItemId);
    if (!active) return [];
    // Both active LODs are Focus. The worker pops older Focus jobs first, so 160
    // must be enqueued before the screen-sized decode. A 640 Focus job would starve it.
    const result: PreviewCandidate[] = focusActiveLods(active, inspectActual, display).map((lod) => ({
      asset: active,
      priority: 'focus' as const,
      lod,
    }));
    const assetsByLayoutIndex = new Map(assets.map((asset) => [asset.layoutIndex, asset]));
    for (const { delta, warmth } of focusNeighborSteps(prefetchDirection)) {
      const neighbor = assetsByLayoutIndex.get(active.layoutIndex + delta);
      if (!neighbor) continue;
      for (const lod of focusNeighborLods(warmth, neighbor, display)) {
        result.push({ asset: neighbor, priority: 'predicted', lod });
      }
    }
    if (photoFilmstripVisible) {
      const requested = new Set(
        result.filter(({ lod }) => lod === BROWSE_PREVIEW_EDGE).map(({ asset }) => asset.locationKey),
      );
      const neighbours = assets.filter(
        (asset) => Math.abs(asset.layoutIndex - active.layoutIndex) <= PHOTO_FILMSTRIP_RADIUS,
      );
      neighbours.sort(
        (left, right) =>
          Math.abs(left.layoutIndex - active.layoutIndex) - Math.abs(right.layoutIndex - active.layoutIndex),
      );
      for (const asset of neighbours) {
        if (!requested.has(asset.locationKey))
          result.push({ asset, priority: 'cache', lod: BROWSE_PREVIEW_EDGE });
      }
    }
    return result;
  }
  if (layoutMode === 'compare') {
    const selected = new Set(selectedItemIds);
    return assets
      .filter((asset) => selected.has(browseItemId(asset)))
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

  const assetsByItemId = new Map(assets.map((asset) => [browseItemId(asset), asset]));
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

function displayedSourceSize(asset: BrowseAsset): { width: number; height: number } | null {
  const width = asset.width ?? 0;
  const height = asset.height ?? 0;
  if (width <= 0 || height <= 0) return null;
  const oriented = asset.quarterTurns % 2 === 1 ? { width: height, height: width } : { width, height };
  const cropWidth = asset.crop?.width ?? 1;
  const cropHeight = asset.crop?.height ?? 1;
  return {
    width: Math.max(1, oriented.width * cropWidth),
    height: Math.max(1, oriented.height * cropHeight),
  };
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
