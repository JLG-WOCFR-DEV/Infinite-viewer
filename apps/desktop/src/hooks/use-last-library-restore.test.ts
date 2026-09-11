import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import { restoreLastLibrary, type LastLibraryRestoreAttempt } from './use-last-library-restore';

const library: ReopenedLibrary = {
  rootId: 'root-1',
  rootPath: 'Photos',
  offset: 0,
  total: 12_000,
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
  it('does not reopen a previous library while the home is idle', async () => {
    const restore = attempt();
    await restoreLastLibrary(restore);
    expect(restore.load).not.toHaveBeenCalled();
    expect(restore.complete).not.toHaveBeenCalled();
    expect(restore.fail).not.toHaveBeenCalled();
  });

  it('does not manufacture an empty library when startup is no longer current', async () => {
    const restore = attempt({ isCurrent: () => false });
    await restoreLastLibrary(restore);
    expect(restore.load).not.toHaveBeenCalled();
    expect(restore.complete).not.toHaveBeenCalled();
    expect(restore.fail).not.toHaveBeenCalled();
  });
});
