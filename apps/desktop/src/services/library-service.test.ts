import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Channel } from '@tauri-apps/api/core';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { scanLibraryFolder, searchLibraryAssets } from './library-service';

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
        assets: [],
      };
    });

    await expect(Effect.runPromise(searchLibraryAssets('root-1', 'bretagne'))).resolves.toMatchObject({
      rootId: 'root-1',
      total: 0,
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

describe('batched library scan IPC boundary', () => {
  it('decodes progress snapshots from the native channel', async () => {
    const progressSnapshots: Array<{ readonly processedCount: number; readonly completed: boolean }> = [];
    mockIPC((command, args) => {
      expect(command).toBe('library_scan_folder');
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      expect(progressChannel).toBeInstanceOf(Channel);
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        rootId: 'root-1',
        processedCount: 2,
        totalCount: 4,
        discoveredCount: 2,
        skippedCount: 1,
        issueCount: 0,
        committedCount: 2,
        completed: false,
      });
      progressChannel.onmessage({
        rootId: 'root-1',
        processedCount: 4,
        totalCount: 4,
        discoveredCount: 4,
        skippedCount: 1,
        issueCount: 0,
        committedCount: 4,
        completed: true,
      });
      return {
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 1,
        issueCount: 0,
        removedLocationCount: 0,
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
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        rootId: 'root-1',
        processedCount: 2,
        totalCount: 4,
        discoveredCount: 2,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 2,
        completed: false,
      });
      progressChannel.onmessage({
        rootId: 'root-1',
        processedCount: 1,
        totalCount: 4,
        discoveredCount: 1,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 1,
        completed: false,
      });
      return {
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        removedLocationCount: 0,
        issues: [],
      };
    });

    await expect(Effect.runPromise(scanLibraryFolder('/photos', () => undefined))).rejects.toThrow(
      /not monotone/,
    );
  });

  it('requires a completed progress snapshot matching the final result', async () => {
    mockIPC((_command, args) => {
      const progressChannel = Reflect.get(args ?? {}, 'onProgress');
      if (!(progressChannel instanceof Channel)) throw new TypeError('Expected a Tauri progress channel');
      progressChannel.onmessage({
        rootId: 'root-1',
        processedCount: 4,
        totalCount: 4,
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        committedCount: 4,
        completed: false,
      });
      return {
        rootId: 'root-1',
        rootPath: '/photos',
        discoveredCount: 4,
        skippedCount: 0,
        issueCount: 0,
        removedLocationCount: 0,
        issues: [],
      };
    });

    await expect(Effect.runPromise(scanLibraryFolder('/photos', () => undefined))).rejects.toThrow(
      /résultat final/,
    );
  });
});
