import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Channel } from '@tauri-apps/api/core';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  addLocationsToManualCollection,
  createManualCollection,
  deleteManualCollection,
  listBrowseFolders,
  listRecentLibraries,
  listManualCollections,
  openLibrary,
  openLastLibrary,
  readAssetNote,
  readBrowsePage,
  readBrowseLocations,
  removeLocationsFromManualCollection,
  scanLibraryFolder,
  librarySearchInvokeArguments,
  searchLibraryAssets,
  setAssetNote,
  setLibraryCanvasPosition,
  setLibraryCanvasPositions,
} from './library-service';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';
const ASSET_ID = '00000000-0000-4000-8000-000000000002';
const LOCATION_ID = '00000000-0000-4000-8000-000000000003';
const COLLECTION_ID = '00000000-0000-4000-8000-000000000004';

function browseLocation(locationKey = LOCATION_ID) {
  return {
    assetId: ASSET_ID,
    locationKey,
    layoutIndex: 4,
    rootId: ROOT_ID,
    relativePath: 'renamed.jpg',
    fileName: 'renamed.jpg',
    mediaType: 'image/jpeg',
    width: 4_000,
    height: 3_000,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
  };
}

beforeEach(() => {
  Object.defineProperty(globalThis, 'window', {
    configurable: true,
    value: globalThis,
  });
});

afterEach(() => {
  clearMocks();
});

describe('library search IPC boundary', () => {
  it('decodes a paged search response before exposing it to React', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_search_assets');
      expect(args).toEqual({ rootId: 'root-1', query: 'bretagne', offset: 0, limit: 40 });
      return {
        rootId: 'root-1',
        query: 'bretagne',
        offset: 0,
        total: 0,
        contextTotal: 0,
        assets: [],
      };
    });

    await expect(Effect.runPromise(searchLibraryAssets('root-1', 'bretagne'))).resolves.toMatchObject({
      rootId: 'root-1',
      total: 0,
      contextTotal: 0,
    });
  });

  it('attaches only the navigation fields that differ from the historical whole-library name order', () => {
    expect(librarySearchInvokeArguments('root-1', 'bretagne', 0, 40)).toEqual({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      limit: 40,
    });
    expect(
      librarySearchInvokeArguments('root-1', 'bretagne', 0, 40, {
        filter: { minimumRating: 4, favoriteOnly: true, label: 'red' },
        sort: { field: 'name', direction: 'desc' },
        collectionId: COLLECTION_ID,
        folderPrefix: 'trip',
      }),
    ).toEqual({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      limit: 40,
      scope: {
        filter: { minimumRating: 4, favoriteOnly: true, label: 'red' },
        sort: { field: 'name', direction: 'desc' },
        collectionId: COLLECTION_ID,
        folderPrefix: 'trip',
      },
    });
    expect(
      librarySearchInvokeArguments('root-1', 'bretagne', 0, 40, {
        filter: { minimumRating: null, favoriteOnly: false, label: null },
        sort: { field: 'name', direction: 'asc' },
        collectionId: null,
        folderPrefix: null,
      }),
    ).toEqual({
      rootId: 'root-1',
      query: 'bretagne',
      offset: 0,
      limit: 40,
    });
  });

  it('rejects malformed native payloads at the Effect schema boundary', async () => {
    mockIPC(() => ({
      rootId: 'root-1',
      query: 'bretagne',
      offset: -1,
      total: 0,
      assets: [],
    }));

    await expect(Effect.runPromise(searchLibraryAssets('root-1', 'bretagne'))).rejects.toThrow(/Expected/);
  });
});

describe('Canvas position IPC boundary', () => {
  it('sends one location-scoped rectangle commit', async () => {
    const payload = {
      rootId: ROOT_ID,
      locationKey: LOCATION_ID,
      rect: [-120, 80, 320, 180] as const,
    };
    mockIPC((command, args) => {
      expect(command).toBe('library_set_canvas_position');
      expect(args).toEqual({ payload });
      return payload;
    });

    await expect(setLibraryCanvasPosition(payload)).resolves.toEqual(payload);
  });

  it('sends one atomic group commit and rejects an empty group', async () => {
    const payload = {
      rootId: ROOT_ID,
      positions: [
        { locationKey: LOCATION_ID, rect: [-120, 80, 320, 180] as const },
        {
          locationKey: '00000000-0000-4000-8000-000000000005',
          rect: [240, 200, 160, 90] as const,
        },
      ],
    };
    mockIPC((command, args) => {
      expect(command).toBe('library_set_canvas_positions');
      expect(args).toEqual({ payload });
      return payload;
    });

    await expect(setLibraryCanvasPositions(payload)).resolves.toEqual(payload);
    await expect(setLibraryCanvasPositions({ rootId: ROOT_ID, positions: [] })).rejects.toThrow(
      /between 1 and 1024/,
    );
  });
});

describe('last library IPC boundary', () => {
  it('decodes a bounded native startup page without exposing a filesystem path', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_open_last_library');
      expect(args).toEqual({ limit: 512 });
      return {
        rootId: ROOT_ID,
        rootPath: 'Photos',
        offset: 0,
        total: 1,
        assets: [browseLocation()],
      };
    });

    await expect(openLastLibrary()).resolves.toMatchObject({
      rootId: ROOT_ID,
      rootPath: 'Photos',
      total: 1,
      assets: [{ canvasRect: null }],
    });
  });

  it('rejects a malformed startup page before it reaches the library store', async () => {
    mockIPC(() => ({ rootId: ROOT_ID, rootPath: 'Photos', offset: -1, total: 0, assets: [] }));
    await expect(openLastLibrary()).rejects.toThrow(/Expected/);
  });
});

describe('recent libraries IPC boundary', () => {
  it('lists bounded display summaries without exposing native paths', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_list_recent_libraries');
      expect(args).toEqual({ limit: 12 });
      return [{ rootId: ROOT_ID, rootPath: 'Photos', total: 42 }];
    });

    await expect(listRecentLibraries()).resolves.toEqual([
      { rootId: ROOT_ID, rootPath: 'Photos', total: 42 },
    ]);
  });

  it('opens only a response correlated to the requested opaque root', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_open_library');
      expect(args).toEqual({ rootId: ROOT_ID, limit: 512 });
      return {
        rootId: ROOT_ID.toUpperCase(),
        rootPath: 'Photos',
        offset: 0,
        total: 1,
        assets: [{ ...browseLocation(), rootId: ROOT_ID.toUpperCase() }],
      };
    });

    await expect(openLibrary(ROOT_ID)).resolves.toMatchObject({ rootPath: 'Photos', total: 1 });
  });

  it('rejects a substituted root before it reaches the store', async () => {
    mockIPC(() => ({
      rootId: '00000000-0000-4000-8000-000000000099',
      rootPath: 'Other',
      offset: 0,
      total: 0,
      assets: [],
    }));

    await expect(openLibrary(ROOT_ID)).rejects.toThrow(/racine demandée/);
  });
});

describe('asset note IPC boundary', () => {
  it('decodes a Unicode note after a native persist', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_set_asset_note');
      expect(args).toEqual({
        payload: { assetId: ASSET_ID, note: 'Café d’été 日本語' },
      });
      return { assetId: ASSET_ID, note: 'Café d’été 日本語' };
    });
    await expect(
      Effect.runPromise(setAssetNote({ assetId: ASSET_ID, note: 'Café d’été 日本語' })),
    ).resolves.toEqual({ assetId: ASSET_ID, note: 'Café d’été 日本語' });
  });

  it('rejects an oversized native note before it reaches React', async () => {
    mockIPC(() => ({ assetId: ASSET_ID, note: 'é'.repeat(8_193) }));
    await expect(Effect.runPromise(readAssetNote(ASSET_ID))).rejects.toThrow(/Expected/);
  });
});

describe('targeted browse refresh IPC boundary', () => {
  it('returns the authoritative row only when every requested location is present', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_locations');
      expect(args).toEqual({ rootId: ROOT_ID, locationKeys: [LOCATION_ID] });
      return { rootId: ROOT_ID, total: 5, assets: [browseLocation()] };
    });
    await expect(Effect.runPromise(readBrowseLocations(ROOT_ID, [LOCATION_ID]))).resolves.toMatchObject({
      total: 5,
      assets: [{ locationKey: LOCATION_ID, layoutIndex: 4 }],
    });
  });

  it('rejects a substituted location before it can enter the store', async () => {
    mockIPC(() => ({
      rootId: ROOT_ID,
      total: 5,
      assets: [browseLocation('00000000-0000-4000-8000-000000000099')],
    }));
    await expect(Effect.runPromise(readBrowseLocations(ROOT_ID, [LOCATION_ID]))).rejects.toThrow(
      /exactement/,
    );
  });
});

describe('classification-filtered browse IPC boundary', () => {
  it('keeps the existing unfiltered command for the empty filter', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_page');
      expect(args).toEqual({ rootId: ROOT_ID, offset: 0, limit: 32 });
      return { rootId: ROOT_ID, offset: 0, total: 0, assets: [] };
    });

    await expect(readBrowsePage(ROOT_ID, 0, 32)).resolves.toMatchObject({ total: 0 });
  });

  it('uses the filtered command when only the browse order changes', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_filtered_page');
      expect(args).toEqual({
        rootId: ROOT_ID,
        offset: 0,
        limit: 32,
        filter: { minimumRating: null, favoriteOnly: false, label: null },
        sort: { field: 'rating', direction: 'desc' },
      });
      return { rootId: ROOT_ID, offset: 0, total: 0, assets: [] };
    });

    await expect(
      readBrowsePage(ROOT_ID, 0, 32, undefined, null, { field: 'rating', direction: 'desc' }),
    ).resolves.toMatchObject({ total: 0 });
  });

  it('sends combined classification filters through the dedicated command', async () => {
    const filter = { minimumRating: 4, favoriteOnly: true, label: 'red' as const };
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_filtered_page');
      expect(args).toEqual({
        rootId: ROOT_ID,
        offset: 8,
        limit: 16,
        filter,
        sort: { field: 'name', direction: 'asc' },
      });
      return { rootId: ROOT_ID, offset: 8, total: 1, assets: [browseLocation()] };
    });

    await expect(readBrowsePage(ROOT_ID, 8, 16, filter)).resolves.toMatchObject({ total: 1 });
  });

  it('routes collection pages through the collection-scoped command', async () => {
    const filter = { minimumRating: null, favoriteOnly: false, label: null };
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_collection_page');
      expect(args).toEqual({
        rootId: ROOT_ID,
        collectionId: COLLECTION_ID,
        offset: 0,
        limit: 32,
        filter,
        sort: { field: 'name', direction: 'asc' },
      });
      return { rootId: ROOT_ID, offset: 0, total: 1, assets: [browseLocation()] };
    });

    await expect(readBrowsePage(ROOT_ID, 0, 32, filter, COLLECTION_ID)).resolves.toMatchObject({
      total: 1,
    });
  });

  it('uses the filtered command when only a folder prefix is set', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_filtered_page');
      expect(args).toEqual({
        rootId: ROOT_ID,
        offset: 0,
        limit: 32,
        filter: { minimumRating: null, favoriteOnly: false, label: null },
        sort: { field: 'name', direction: 'asc' },
        folderPrefix: 'travel/italy',
      });
      return { rootId: ROOT_ID, offset: 0, total: 1, assets: [browseLocation()] };
    });

    await expect(
      readBrowsePage(ROOT_ID, 0, 32, undefined, null, undefined, 'travel/italy'),
    ).resolves.toMatchObject({ total: 1 });
  });

  it('decodes the folder tree without sending pixels or absolute paths', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_list_browse_folders');
      expect(args).toEqual({ rootId: ROOT_ID, collectionId: COLLECTION_ID });
      return [{ prefix: 'travel/italy', name: 'italy', depth: 1, assetCount: 2 }];
    });

    await expect(listBrowseFolders(ROOT_ID, COLLECTION_ID)).resolves.toEqual([
      { prefix: 'travel/italy', name: 'italy', depth: 1, assetCount: 2 },
    ]);
  });
});

describe('manual collection IPC boundary', () => {
  it('decodes summaries and correlates membership mutations', async () => {
    const calls: Array<{ readonly command: string; readonly args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      if (command === 'library_list_collections') {
        return [{ collectionId: COLLECTION_ID, name: 'Portfolio', assetCount: 1 }];
      }
      if (command === 'library_add_to_collection') {
        return { collectionId: COLLECTION_ID.toUpperCase(), changedCount: 1 };
      }
      if (command === 'library_remove_from_collection') {
        return { collectionId: COLLECTION_ID, changedCount: 1 };
      }
      throw new Error(`Unexpected command ${command}`);
    });

    await expect(listManualCollections(ROOT_ID)).resolves.toEqual([
      { collectionId: COLLECTION_ID, name: 'Portfolio', assetCount: 1 },
    ]);
    await expect(addLocationsToManualCollection(ROOT_ID, COLLECTION_ID, [LOCATION_ID])).resolves.toEqual({
      collectionId: COLLECTION_ID.toUpperCase(),
      changedCount: 1,
    });
    await expect(removeLocationsFromManualCollection(ROOT_ID, COLLECTION_ID, [LOCATION_ID])).resolves.toEqual(
      {
        collectionId: COLLECTION_ID,
        changedCount: 1,
      },
    );
    expect(calls).toEqual([
      { command: 'library_list_collections', args: { rootId: ROOT_ID } },
      {
        command: 'library_add_to_collection',
        args: { rootId: ROOT_ID, collectionId: COLLECTION_ID, locationKeys: [LOCATION_ID] },
      },
      {
        command: 'library_remove_from_collection',
        args: { rootId: ROOT_ID, collectionId: COLLECTION_ID, locationKeys: [LOCATION_ID] },
      },
    ]);
  });

  it('creates and deletes a bounded collection through opaque identifiers', async () => {
    const calls: Array<{ readonly command: string; readonly args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      if (command === 'library_create_collection') {
        return { collectionId: COLLECTION_ID, name: 'Portfolio', assetCount: 0 };
      }
      if (command === 'library_delete_collection') {
        return true;
      }
      throw new Error(`Unexpected command ${command}`);
    });

    await expect(createManualCollection('Portfolio')).resolves.toMatchObject({
      collectionId: COLLECTION_ID,
    });
    await expect(deleteManualCollection(COLLECTION_ID)).resolves.toBe(true);
    expect(calls).toEqual([
      { command: 'library_create_collection', args: { name: 'Portfolio' } },
      { command: 'library_delete_collection', args: { collectionId: COLLECTION_ID } },
    ]);
  });

  it('rejects a substituted collection mutation response', async () => {
    mockIPC(() => ({
      collectionId: '00000000-0000-4000-8000-000000000099',
      changedCount: 1,
    }));
    await expect(addLocationsToManualCollection(ROOT_ID, COLLECTION_ID, [LOCATION_ID])).rejects.toThrow(
      /collection demandée/,
    );
  });
});

describe('batched library scan IPC boundary', () => {
  it('decodes progress snapshots from the native channel', async () => {
    const progressSnapshots: Array<{ readonly processedCount: number; readonly completed: boolean }> = [];
    mockIPC((command, args) => {
      expect(command).toBe('library_scan_folder');
      const scanId = Reflect.get(args ?? {}, 'scanId');
      expect(scanId).toEqual(expect.any(String));
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      expect(progressChannel).toBeInstanceOf(Channel);
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 2,
        totalCount: 4,
        discoveredCount: 2,
        skippedCount: 1,
        issueCount: 0,
        committedCount: 2,
        recoveredFromScanId: null,
        completed: false,
      });
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 4,
        totalCount: 4,
        discoveredCount: 4,
        skippedCount: 1,
        issueCount: 0,
        committedCount: 4,
        recoveredFromScanId: null,
        completed: true,
      });
      return {
        scanId,
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 1,
        issueCount: 0,
        removedLocationCount: 0,
        recoveredFromScanId: null,
        issues: [],
      };
    });

    const result = await Effect.runPromise(
      scanLibraryFolder('/photos', ({ processedCount, completed }) => {
        progressSnapshots.push({ processedCount, completed });
      }),
    );

    expect(progressSnapshots).toEqual([
      { processedCount: 2, completed: false },
      { processedCount: 4, completed: true },
    ]);
    expect(result.discoveredCount).toBe(4);
  });

  it('rejects a regressive native progress stream', async () => {
    mockIPC((_command, args) => {
      const scanId = Reflect.get(args ?? {}, 'scanId');
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 2,
        totalCount: 4,
        discoveredCount: 2,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 2,
        recoveredFromScanId: null,
        completed: false,
      });
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 1,
        totalCount: 4,
        discoveredCount: 1,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 1,
        recoveredFromScanId: null,
        completed: false,
      });
      return {
        scanId,
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        removedLocationCount: 0,
        recoveredFromScanId: null,
        issues: [],
      };
    });

    await expect(Effect.runPromise(scanLibraryFolder('/photos', () => undefined))).rejects.toThrow(
      /not monotone/,
    );
  });

  it('requires a completed progress snapshot matching the final result', async () => {
    mockIPC((_command, args) => {
      const scanId = Reflect.get(args ?? {}, 'scanId');
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 4,
        totalCount: 4,
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 4,
        recoveredFromScanId: null,
        completed: false,
      });
      return {
        scanId,
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        removedLocationCount: 0,
        recoveredFromScanId: null,
        issues: [],
      };
    });

    await expect(Effect.runPromise(scanLibraryFolder('/photos', () => undefined))).rejects.toThrow(
      /résultat final/,
    );
  });

  it('interrupts the matching native scan when the Effect is aborted', async () => {
    let activeScanId: string | null = null;
    let cancelledScanId: string | null = null;
    let waitedScanId: string | null = null;
    let activeProgressChannel: Channel | null = null;
    let acceptedProgressCount = 0;
    mockIPC((command, args) => {
      if (command === 'library_scan_folder') {
        activeScanId = String(Reflect.get(args ?? {}, 'scanId'));
        const progressChannel = Reflect.get(args ?? {}, 'onProgress');
        if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
        activeProgressChannel = progressChannel;
        return new Promise(() => undefined);
      }
      if (command === 'library_cancel_scan') {
        cancelledScanId = String(Reflect.get(args ?? {}, 'scanId'));
        return true;
      }
      if (command === 'library_wait_scan_idle') {
        waitedScanId = String(Reflect.get(args ?? {}, 'scanId'));
        return true;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const controller = new AbortController();
    const scan = Effect.runPromise(
      scanLibraryFolder('/photos', () => {
        acceptedProgressCount += 1;
      }),
      {
        signal: controller.signal,
      },
    );
    await vi.waitFor(() => expect(activeScanId).not.toBeNull());

    controller.abort();

    await expect(scan).rejects.toBeInstanceOf(Error);
    await vi.waitFor(() => expect(cancelledScanId).toBe(activeScanId));
    await vi.waitFor(() => expect(waitedScanId).toBe(activeScanId));
    const lateProgressChannel = activeProgressChannel as Channel | null;
    if (!lateProgressChannel || !activeScanId) throw new TypeError('Expected an active native scan');
    lateProgressChannel.onmessage({
      scanId: activeScanId,
      rootId: 'root-1',
      processedCount: 1,
      totalCount: 1,
      discoveredCount: 1,
      skippedCount: 0,
      issueCount: 0,
      committedCount: 1,
      recoveredFromScanId: null,
      completed: true,
    });
    expect(acceptedProgressCount).toBe(0);
  });

  it('allocates a fresh native identity for every Effect execution', async () => {
    const scanIds: string[] = [];
    mockIPC((command, args) => {
      if (command !== 'library_scan_folder') throw new Error(`Unexpected command: ${command}`);
      const scanId = String(Reflect.get(args ?? {}, 'scanId'));
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      scanIds.push(scanId);
      progressChannel.onmessage({
        scanId,
        rootId: 'root-1',
        processedCount: 0,
        totalCount: 0,
        discoveredCount: 0,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 0,
        recoveredFromScanId: null,
        completed: true,
      });
      return {
        scanId,
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 0,
        skippedCount: 0,
        issueCount: 0,
        removedLocationCount: 0,
        recoveredFromScanId: null,
        issues: [],
      };
    });
    const reusableScan = scanLibraryFolder('/photos', () => undefined);

    await Effect.runPromise(reusableScan);
    await Effect.runPromise(reusableScan);

    expect(scanIds).toHaveLength(2);
    expect(scanIds[0]).not.toBe(scanIds[1]);
  });
});
