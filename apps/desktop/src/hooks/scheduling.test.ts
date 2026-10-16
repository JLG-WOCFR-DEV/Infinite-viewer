import type { BrowseAsset, ViewportPageWindow, ViewportVisibilitySnapshot } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import { browseWindowKey, shouldLoadBrowseWindow } from './browse-window-scheduling';
import {
  BROWSE_PREVIEW_EDGE,
  FOCUS_PREVIEW_EDGE,
  INSPECT_PREVIEW_EDGE,
  PHOTO_DETAIL_EDGE,
  availablePreviewSlots,
  buildPreviewCandidates,
  focusFitDisplayLod,
  focusNeighborSteps,
  inspectPreviewEdge,
  isVectorMediaType,
  holdFailedPreviewKey,
  previewKey,
  rearmSubmittedPreviewKeys,
  releaseFailedPreviewKeys,
  type FocusDisplayTarget,
} from './preview-scheduling';

const assets = Array.from({ length: 120 }, (_, index) => asset(index));

const RETINA_FIT: FocusDisplayTarget = { cssWidth: 1_800, cssHeight: 1_200, dpiScale: 2, fitMarginCss: 48 };
const SMALL_FIT: FocusDisplayTarget = { cssWidth: 800, cssHeight: 600, dpiScale: 1, fitMarginCss: 48 };
const IMMERSIVE_FIT: FocusDisplayTarget = { cssWidth: 1_800, cssHeight: 1_200, dpiScale: 2, fitMarginCss: 0 };

function visibility(
  sceneRevision: number,
  visibleItemIds: string[] = [],
  overscanItemIds: string[] = [],
): ViewportVisibilitySnapshot {
  return {
    visibleItemIds,
    overscanItemIds,
    sceneRevision,
    viewportCssWidth: 0,
    viewportCssHeight: 0,
    dpiScale: 1,
  };
}

function locationKey(index: number): string {
  return `00000000-0000-4000-8000-${index.toString().padStart(12, '0')}`;
}

function asset(index: number): BrowseAsset {
  return {
    assetId: `asset-${index}`,
    locationKey: locationKey(index),
    layoutIndex: index,
    rootId: 'root',
    relativePath: `${index}.jpg`,
    fileName: `${index}.jpg`,
    mediaType: 'image/jpeg',
    width: 4000,
    height: 3000,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: index === 2 ? 7 : 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  };
}

describe('browse and preview scheduling', () => {
  it('uses a bounded fallback before native visibility is ready', () => {
    const candidates = buildPreviewCandidates(assets, visibility(0));
    expect(candidates).toHaveLength(96);
    expect(candidates.slice(0, 32).every(({ priority }) => priority === 'visible')).toBe(true);
    expect(candidates.slice(32).every(({ priority }) => priority === 'overscan')).toBe(true);
  });

  it('deduplicates visible and overscan assets without changing priority order', () => {
    const candidates = buildPreviewCandidates(
      assets,
      visibility(12, [locationKey(2), locationKey(1)], [locationKey(1), locationKey(4)]),
    );
    expect(candidates.map(({ asset: item, priority }) => [item.assetId, priority])).toEqual([
      ['asset-2', 'visible'],
      ['asset-1', 'visible'],
      ['asset-4', 'overscan'],
    ]);
  });

  it('schedules progressive Focus previews and immediate neighbours', () => {
    const candidates = buildPreviewCandidates(
      assets.slice(0, 3),
      visibility(2),
      'focus',
      locationKey(1),
      [],
      false,
      RETINA_FIT,
    );
    expect(candidates.map(({ asset: item, priority, lod }) => [item.assetId, priority, lod])).toEqual([
      ['asset-1', 'focus', BROWSE_PREVIEW_EDGE],
      ['asset-1', 'focus', 2_944],
      ['asset-0', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-0', 'predicted', FOCUS_PREVIEW_EDGE],
      ['asset-2', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-2', 'predicted', FOCUS_PREVIEW_EDGE],
    ]);
    const thirdAsset = assets[2];
    expect(thirdAsset).toBeDefined();
    if (!thirdAsset) throw new TypeError('The third scheduling fixture is missing');
    expect(previewKey(thirdAsset)).toBe(`${locationKey(2)}:asset-2:7:160`);
  });

  it('keeps only the 160 Focus job until the viewport size is known', () => {
    const first = assets[0];
    expect(first).toBeDefined();
    if (!first) throw new TypeError('The first scheduling fixture is missing');
    const candidates = buildPreviewCandidates([first], visibility(1), 'focus', locationKey(0));
    expect(candidates.map(({ lod }) => lod)).toEqual([BROWSE_PREVIEW_EDGE]);
    expect(candidates.every(({ priority }) => priority === 'focus')).toBe(true);
  });

  it('requests cheap thumbnails for the visible rail on a cold Photo entry', () => {
    const candidates = buildPreviewCandidates(
      assets,
      visibility(1),
      'focus',
      locationKey(0),
      [],
      false,
      null,
      0,
      true,
    );
    expect(
      candidates.filter(({ lod }) => lod === BROWSE_PREVIEW_EDGE).map(({ asset: item }) => item.layoutIndex),
    ).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8]);
    expect(
      candidates
        .filter(({ asset: item }) => item.layoutIndex > 1)
        .every(({ lod, priority }) => lod === BROWSE_PREVIEW_EDGE && priority === 'cache'),
    ).toBe(true);
  });

  it('prefetches farther ahead in the last Photo navigation direction', () => {
    expect(focusNeighborSteps(1).map(({ delta, warmth }) => [delta, warmth])).toEqual([
      [1, 'screen'],
      [2, 'browse'],
      [3, 'browse'],
      [-1, 'browse'],
    ]);
    const candidates = buildPreviewCandidates(
      assets.slice(0, 6),
      visibility(2),
      'focus',
      locationKey(2),
      [],
      false,
      SMALL_FIT,
      1,
    );
    expect(candidates.map(({ asset: item, priority, lod }) => [item.assetId, priority, lod])).toEqual([
      ['asset-2', 'focus', BROWSE_PREVIEW_EDGE],
      ['asset-2', 'focus', 672],
      ['asset-3', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-3', 'predicted', 672],
      ['asset-4', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-5', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-1', 'predicted', BROWSE_PREVIEW_EDGE],
    ]);
  });

  it('requests a screen-sized decode only for the next photo in the travel direction', () => {
    const candidates = buildPreviewCandidates(
      assets.slice(0, 4),
      visibility(2),
      'focus',
      locationKey(1),
      [],
      false,
      RETINA_FIT,
      1,
    );
    expect(candidates.map(({ asset: item, priority, lod }) => [item.assetId, priority, lod])).toEqual([
      ['asset-1', 'focus', BROWSE_PREVIEW_EDGE],
      ['asset-1', 'focus', 2_944],
      ['asset-2', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-2', 'predicted', 2_944],
      ['asset-3', 'predicted', BROWSE_PREVIEW_EDGE],
      ['asset-0', 'predicted', BROWSE_PREVIEW_EDGE],
    ]);
  });

  it('requests a screen-sized decode on Retina Fit instead of 4096', () => {
    const first = assets[0];
    expect(first).toBeDefined();
    if (!first) throw new TypeError('The first scheduling fixture is missing');
    expect(focusFitDisplayLod(first, RETINA_FIT)).toBe(2_944);
    expect(focusFitDisplayLod(first, SMALL_FIT)).toBe(672);
    expect(focusFitDisplayLod(first, IMMERSIVE_FIT)).toBe(3_200);
    expect(focusFitDisplayLod({ ...first, width: 400, height: 300 }, IMMERSIVE_FIT)).toBe(400);
    const candidates = buildPreviewCandidates(
      [first],
      visibility(1),
      'focus',
      locationKey(0),
      [],
      false,
      SMALL_FIT,
    );
    expect(candidates.map(({ lod }) => lod)).toEqual([BROWSE_PREVIEW_EDGE, 672]);
    expect(candidates.every(({ priority }) => priority === 'focus')).toBe(true);
  });

  it('requests only photo-detail when inspecting at actual size', () => {
    const candidates = buildPreviewCandidates(
      assets.slice(0, 1),
      visibility(1),
      'focus',
      locationKey(0),
      [],
      true,
    );
    expect(candidates.map(({ lod, priority }) => [priority, lod])).toEqual([['focus', PHOTO_DETAIL_EDGE]]);
  });

  it('requests a viewport-bounded decode when source pixels are unknown', () => {
    const first = assets[0];
    expect(first).toBeDefined();
    if (!first) throw new TypeError('The first scheduling fixture is missing');
    const unknown = { ...first, width: null, height: null };
    const pending = buildPreviewCandidates([unknown], visibility(1), 'focus', locationKey(0));
    expect(pending.map(({ lod }) => lod)).toEqual([BROWSE_PREVIEW_EDGE]);
    const candidates = buildPreviewCandidates(
      [unknown],
      visibility(1),
      'focus',
      locationKey(0),
      [],
      false,
      RETINA_FIT,
    );
    expect(candidates.map(({ lod }) => lod)).toEqual([BROWSE_PREVIEW_EDGE, 3_408]);
    expect(inspectPreviewEdge(unknown)).toBe(INSPECT_PREVIEW_EDGE);
    expect(inspectPreviewEdge(unknown, true)).toBe(PHOTO_DETAIL_EDGE);
  });

  it('requests photo-detail LOD for SVG regardless of intrinsic CSS pixels', () => {
    const first = assets[0];
    expect(first).toBeDefined();
    if (!first) throw new TypeError('The first scheduling fixture is missing');
    const icon = { ...first, mediaType: 'image/svg+xml', width: 24, height: 24 };
    expect(isVectorMediaType(icon.mediaType)).toBe(true);
    expect(inspectPreviewEdge(icon)).toBe(PHOTO_DETAIL_EDGE);
    expect(inspectPreviewEdge(icon, true)).toBe(PHOTO_DETAIL_EDGE);
  });

  it('schedules high-detail previews for at most six compared selections', () => {
    const selected = assets.slice(1, 9).map(({ locationKey: itemId }) => itemId);
    const candidates = buildPreviewCandidates(
      assets.slice(0, 10),
      visibility(2),
      'compare',
      locationKey(1),
      selected,
    );
    expect(candidates).toHaveLength(12);
    expect(candidates.map(({ asset: item, lod }) => [item.assetId, lod])).toEqual(
      assets.slice(1, 7).flatMap((item) => [
        [item.assetId, BROWSE_PREVIEW_EDGE],
        [item.assetId, FOCUS_PREVIEW_EDGE],
      ]),
    );
  });

  it('bounds active media jobs and virtual window reloads', () => {
    expect(availablePreviewSlots(-1)).toBe(24);
    expect(availablePreviewSlots(23)).toBe(1);
    expect(availablePreviewSlots(40)).toBe(0);

    const target: ViewportPageWindow = {
      offset: 512,
      limit: 512,
      total: 50_000,
      sceneRevision: 2,
      virtualized: true,
    };
    expect(browseWindowKey(target)).toBe('512:512:50000');
    expect(shouldLoadBrowseWindow(target, { offset: 0, limit: 512, total: 50_000 })).toBe(true);
    expect(shouldLoadBrowseWindow(target, { offset: 512, limit: 512, total: 50_000 })).toBe(false);
  });

  it('ignores an old native page window while a smaller library is being synchronized', () => {
    const previousWindow: ViewportPageWindow = {
      offset: 4_096,
      limit: 1_024,
      total: 10_000,
      sceneRevision: 9,
      virtualized: true,
    };
    expect(shouldLoadBrowseWindow(previousWindow, { offset: 0, limit: 3, total: 3 })).toBe(false);
  });

  it('ignores an old native page window while the current result is growing', () => {
    const previousWindow: ViewportPageWindow = {
      offset: 512,
      limit: 512,
      total: 2_000,
      sceneRevision: 12,
      virtualized: true,
    };
    expect(shouldLoadBrowseWindow(previousWindow, { offset: 0, limit: 512, total: 10_000 })).toBe(false);
    expect(
      shouldLoadBrowseWindow({ ...previousWindow, total: 10_000 }, { offset: 0, limit: 512, total: 10_000 }),
    ).toBe(true);
  });

  it('holds failed previews until recovery is explicitly requested', () => {
    const submitted = new Set(['preview-a', 'preview-b']);
    const failed = new Set<string>();

    holdFailedPreviewKey(submitted, failed, 'preview-a');
    expect(submitted.has('preview-a')).toBe(true);
    expect(failed).toEqual(new Set(['preview-a']));

    releaseFailedPreviewKeys(submitted, failed);
    expect(submitted.has('preview-a')).toBe(false);
    expect(submitted.has('preview-b')).toBe(true);
    expect(failed.size).toBe(0);
  });

  it('rearms completed previews after renderer recovery without duplicating active jobs', () => {
    const submitted = new Set(['completed-preview', 'active-preview']);
    const activeJobs = new Map([['job-1', { key: 'active-preview' }]]);

    rearmSubmittedPreviewKeys(submitted, activeJobs);

    expect(submitted).toEqual(new Set(['active-preview']));
  });
});
