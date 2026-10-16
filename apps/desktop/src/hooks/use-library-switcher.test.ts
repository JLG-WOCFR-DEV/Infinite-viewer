import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi, type Mock } from 'vitest';

import {
  switchRecentLibrary,
  shouldListRecentLibraries,
  useLibrarySwitcher,
  type SwitchRecentLibraryAttempt,
} from './use-library-switcher';
import { useLibraryStore } from '../stores/use-library-store';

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

type OpenLibrary = (rootId: string) => Promise<ReopenedLibrary | null>;
type CaptureSwitcher = (value: ReturnType<typeof useLibrarySwitcher>) => void;

function SwitcherProbe({ open, capture }: { readonly open: OpenLibrary; readonly capture: CaptureSwitcher }) {
  capture(
    useLibrarySwitcher({
      rootId: null,
      status: 'ready',
      isBlocked: () => false,
      list: async () => [],
      open,
      beforeSwitch: () => undefined,
    }),
  );
  return null;
}

function switcher(open: OpenLibrary) {
  const capture = vi.fn<CaptureSwitcher>();
  renderToStaticMarkup(createElement(SwitcherProbe, { open, capture }));
  const captured = capture.mock.calls[0]?.[0];
  if (!captured) throw new Error('Missing library switcher');
  return captured;
}

describe('library switching from an aggregate view', () => {
  it('accepts the requested root when the displayed aggregate has no root but the store retains one', async () => {
    const previous = useLibraryStore.getState();
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const open = vi.fn<OpenLibrary>(async () => library());
    try {
      await switcher(open).switchTo(SECOND_ROOT);
      expect(open).toHaveBeenCalledWith(SECOND_ROOT);
      expect(useLibraryStore.getState().rootId).toBe(SECOND_ROOT);
      expect(useLibraryStore.getState().status).toBe('ready');
    } finally {
      useLibraryStore.setState(previous, true);
    }
  });

  it('reopens the retained root when returning to it from the aggregate', async () => {
    const previous = useLibraryStore.getState();
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const open = vi.fn<OpenLibrary>(async () => ({ ...library(), rootId: FIRST_ROOT }));
    try {
      await switcher(open).switchTo(FIRST_ROOT);
      expect(open).toHaveBeenCalledWith(FIRST_ROOT);
      expect(useLibraryStore.getState().status).toBe('ready');
    } finally {
      useLibraryStore.setState(previous, true);
    }
  });

  it('still rejects a result if another root takes ownership during the load', async () => {
    const previous = useLibraryStore.getState();
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const replacement = '00000000-0000-4000-8000-000000000003';
    try {
      await switcher(async () => {
        useLibraryStore.setState({ rootId: replacement, status: 'ready' });
        return library();
      }).switchTo(SECOND_ROOT);
      expect(useLibraryStore.getState().rootId).toBe(replacement);
      expect(useLibraryStore.getState().status).toBe('ready');
    } finally {
      useLibraryStore.setState(previous, true);
    }
  });
});
