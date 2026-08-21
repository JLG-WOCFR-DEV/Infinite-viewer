import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import { restoreLastLibrary, type LastLibraryRestoreAttempt } from './use-last-library-restore';

const library: ReopenedLibrary = {
  rootId: 'root-1',
  rootPath: 'Photos',
  offset: 0,
  total: 0,
  assets: [],
};

function attempt(overrides: Partial<LastLibraryRestoreAttempt> = {}): LastLibraryRestoreAttempt {
  return {
    isCurrent: vi.fn<LastLibraryRestoreAttempt['isCurrent']>(() => true),
    load: vi.fn<LastLibraryRestoreAttempt['load']>(async () => library),
    complete: vi.fn<LastLibraryRestoreAttempt['complete']>(),
    fail: vi.fn<LastLibraryRestoreAttempt['fail']>(),
    ...overrides,
  };
}

describe('restoreLastLibrary', () => {
  it('publishes the most recently completed library while startup is still current', async () => {
    const restore = attempt();
    await restoreLastLibrary(restore);
    expect(restore.complete).toHaveBeenCalledWith(library);
    expect(restore.fail).not.toHaveBeenCalled();
  });

  it('does not overwrite a library selected while the native lookup is pending', async () => {
    let resolveLibrary: ((value: ReopenedLibrary) => void) | undefined;
    let current = true;
    const restore = attempt({
      isCurrent: () => current,
      load: () =>
        new Promise((resolve) => {
          resolveLibrary = resolve;
        }),
    });
    const pending = restoreLastLibrary(restore);
    current = false;
    resolveLibrary?.(library);
    await pending;
    expect(restore.complete).not.toHaveBeenCalled();
  });

  it('reports a current native lookup failure without manufacturing an empty library', async () => {
    const restore = attempt({
      load: vi.fn<LastLibraryRestoreAttempt['load']>(async () =>
        Promise.reject(new Error('catalog unavailable')),
      ),
    });
    await restoreLastLibrary(restore);
    expect(restore.fail).toHaveBeenCalledWith('catalog unavailable');
    expect(restore.complete).not.toHaveBeenCalled();
  });
});
