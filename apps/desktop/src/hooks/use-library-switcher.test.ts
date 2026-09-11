import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { describe, expect, it, vi, type Mock } from 'vitest';

import {
  switchRecentLibrary,
  shouldListRecentLibraries,
  type SwitchRecentLibraryAttempt,
} from './use-library-switcher';

const FIRST_ROOT = '00000000-0000-4000-8000-000000000001';
const SECOND_ROOT = '00000000-0000-4000-8000-000000000002';

function library(): ReopenedLibrary {
  return { rootId: SECOND_ROOT, rootPath: 'Studio', offset: 0, total: 0, assets: [] };
}

type AttemptOverrides = Partial<
  Omit<SwitchRecentLibraryAttempt, 'prepare' | 'setStatus' | 'complete' | 'fail'>
>;

function attempt(overrides: AttemptOverrides = {}): SwitchRecentLibraryAttempt & {
  readonly prepare: Mock<SwitchRecentLibraryAttempt['prepare']>;
  readonly setStatus: Mock<SwitchRecentLibraryAttempt['setStatus']>;
  readonly complete: Mock<SwitchRecentLibraryAttempt['complete']>;
  readonly fail: Mock<SwitchRecentLibraryAttempt['fail']>;
} {
  return {
    currentRootId: FIRST_ROOT,
    requestedRootId: SECOND_ROOT,
    isBlocked: () => false,
    isCurrent: () => true,
    load: async () => library(),
    prepare: vi.fn<SwitchRecentLibraryAttempt['prepare']>(),
    setStatus: vi.fn<SwitchRecentLibraryAttempt['setStatus']>(),
    complete: vi.fn<SwitchRecentLibraryAttempt['complete']>(),
    fail: vi.fn<SwitchRecentLibraryAttempt['fail']>(),
    ...overrides,
  };
}

describe('switchRecentLibrary', () => {
  it('opens a different root and completes only after the correlated load', async () => {
    const run = attempt();

    await expect(switchRecentLibrary(run)).resolves.toBe(true);
    expect(run.prepare).toHaveBeenCalledOnce();
    expect(run.setStatus).toHaveBeenCalledWith('selecting');
    expect(run.complete).toHaveBeenCalledWith(library());
    expect(run.fail).not.toHaveBeenCalled();
  });

  it('does not reopen the active root or bypass a blocking operation', async () => {
    const sameRoot = attempt({ requestedRootId: FIRST_ROOT.toUpperCase() });
    const blocked = attempt({ isBlocked: () => true });

    await expect(switchRecentLibrary(sameRoot)).resolves.toBe(false);
    await expect(switchRecentLibrary(blocked)).resolves.toBe(false);
    expect(sameRoot.prepare).not.toHaveBeenCalled();
    expect(blocked.prepare).not.toHaveBeenCalled();
    expect(sameRoot.setStatus).not.toHaveBeenCalled();
    expect(blocked.setStatus).not.toHaveBeenCalled();
  });

  it('fences a late result and reports only a current failure', async () => {
    const stale = attempt({ isCurrent: () => false });
    const failed = attempt({ load: async () => Promise.reject(new Error('unavailable')) });

    await expect(switchRecentLibrary(stale)).resolves.toBe(false);
    expect(stale.complete).not.toHaveBeenCalled();
    expect(stale.fail).not.toHaveBeenCalled();
    await expect(switchRecentLibrary(failed)).resolves.toBe(false);
    expect(failed.fail).toHaveBeenCalledWith('unavailable');
  });
});

describe('shouldListRecentLibraries', () => {
  it('lists recents on idle home and after a ready or failed library, not during a scan', () => {
    expect(shouldListRecentLibraries('idle')).toBe(true);
    expect(shouldListRecentLibraries('ready')).toBe(true);
    expect(shouldListRecentLibraries('error')).toBe(true);
    expect(shouldListRecentLibraries('selecting')).toBe(false);
    expect(shouldListRecentLibraries('scanning')).toBe(false);
  });
});
