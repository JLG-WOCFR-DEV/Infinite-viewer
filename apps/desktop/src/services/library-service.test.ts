import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { searchLibraryAssets } from './library-service';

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
