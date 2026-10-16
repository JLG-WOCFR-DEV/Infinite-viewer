import type { BrowseAsset } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import type { PaletteCommand } from '../components/command-palette-model';
import { IDLE_SEARCH_STATE, type LibrarySearchState } from './use-library-search';
import {
  createPaletteAssetPage,
  planLibrarySearchActivation,
  runEnabledPaletteCommand,
} from './use-application-command-palette';

function asset(): BrowseAsset {
  return {
    assetId: 'asset-1',
    locationKey: 'location-1',
    layoutIndex: 42,
    rootId: '00000000-0000-4000-8000-000000000001',
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 1,
    height: 1,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  };
}

function command(run: () => void, disabled = false): PaletteCommand {
  return { id: 'test', label: 'Test', group: 'Test', meta: '', icon: null, disabled, run };
}

describe('application command palette contracts', () => {
  it('projects one search result into the bounded Focus page expected by the library store', () => {
    expect(createPaletteAssetPage(asset(), 1_000)).toEqual({
      rootId: '00000000-0000-4000-8000-000000000001',
      offset: 42,
      total: 1_000,
      assets: [asset()],
    });
  });

  it('opens Photo on the navigable total so index 43 is not shown against a filtered total of 2', () => {
    const hit = asset();
    const requestKey = 'current';
    const search: LibrarySearchState = {
      status: 'success',
      error: null,
      responseKey: requestKey,
      page: {
        rootId: hit.rootId,
        query: 'bretagne',
        offset: 0,
        total: 1,
        contextTotal: 100,
        assets: [hit],
      },
    };
    expect(
      planLibrarySearchActivation({
        scope: 'active',
        requestKey,
        search,
        asset: hit,
        temporarySessionActive: false,
      }),
    ).toEqual({
      page: { rootId: hit.rootId, offset: 42, total: 100, assets: [hit] },
      beginTemporary: false,
    });
    expect(
      planLibrarySearchActivation({
        scope: 'library',
        requestKey,
        search,
        asset: hit,
        temporarySessionActive: false,
      })?.beginTemporary,
    ).toBe(true);
    const filteredOut: LibrarySearchState = {
      ...search,
      page: search.page ? { ...search.page, contextTotal: 2 } : null,
    };
    expect(
      planLibrarySearchActivation({
        scope: 'active',
        requestKey,
        search: filteredOut,
        asset: hit,
        temporarySessionActive: false,
      }),
    ).toBeNull();
    expect(
      planLibrarySearchActivation({
        scope: 'active',
        requestKey: 'stale',
        search,
        asset: hit,
        temporarySessionActive: false,
      }),
    ).toBeNull();
    expect(
      planLibrarySearchActivation({
        scope: 'library',
        requestKey,
        search: IDLE_SEARCH_STATE,
        asset: hit,
        temporarySessionActive: false,
      }),
    ).toBeNull();
  });

  it('runs and closes an enabled command exactly once', () => {
    const run = vi.fn<() => void>();
    const close = vi.fn<() => void>();
    expect(runEnabledPaletteCommand(command(run), close)).toBe(true);
    expect(run).toHaveBeenCalledOnce();
    expect(close).toHaveBeenCalledOnce();
  });

  it('keeps the palette open when a disabled command is requested', () => {
    const run = vi.fn<() => void>();
    const close = vi.fn<() => void>();
    expect(runEnabledPaletteCommand(command(run, true), close)).toBe(false);
    expect(run).not.toHaveBeenCalled();
    expect(close).not.toHaveBeenCalled();
  });
});
