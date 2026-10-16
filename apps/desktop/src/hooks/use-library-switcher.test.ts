// @vitest-environment jsdom

import type { ReopenedLibrary } from '@infinite-viewer/contracts';
import { act, createElement, StrictMode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';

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
const list = async () => [];
const isBlocked = () => false;
const beforeSwitch = () => {};
function SwitcherProbe({
  open,
  requestedRootId,
}: {
  readonly open: OpenLibrary;
  readonly requestedRootId: string;
}) {
  const switcher = useLibrarySwitcher({ rootId: null, status: 'ready', isBlocked, list, open, beforeSwitch });
  return createElement(
    'button',
    {
      type: 'button',
      disabled: switcher.switchingRootId !== null,
      onClick: () => {
        void switcher.switchTo(requestedRootId);
      },
    },
    switcher.switchingRootId ? 'Ouverture' : 'Ouvrir',
  );
}
let mountedRoot: Root | null = null;
let container: HTMLDivElement | null = null;
let previousStore = useLibraryStore.getState();
beforeEach(() => {
  previousStore = useLibraryStore.getState();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
});
afterEach(async () => {
  const root = mountedRoot;
  if (root)
    await act(async () => {
      root.unmount();
    });
  mountedRoot = null;
  container?.remove();
  container = null;
  useLibraryStore.setState(previousStore, true);
  vi.unstubAllGlobals();
});
async function mountSwitcher(open: OpenLibrary, requestedRootId = SECOND_ROOT) {
  container = document.createElement('div');
  document.body.append(container);
  const root = createRoot(container);
  mountedRoot = root;
  await act(async () => {
    root.render(createElement(StrictMode, null, createElement(SwitcherProbe, { open, requestedRootId })));
  });
  const button = container.querySelector('button');
  if (!(button instanceof HTMLButtonElement)) throw new Error('Missing library switch button');
  return button;
}

describe('library switching from an aggregate view', () => {
  it('accepts the requested root when the displayed aggregate has no root but the store retains one', async () => {
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const open = vi.fn<OpenLibrary>(async () => library());
    const button = await mountSwitcher(open);
    await act(async () => {
      button.click();
    });
    expect(open).toHaveBeenCalledWith(SECOND_ROOT);
    expect(useLibraryStore.getState().rootId).toBe(SECOND_ROOT);
    expect(useLibraryStore.getState().status).toBe('ready');
    expect(button.disabled).toBe(false);
  });

  it('reopens the retained root when returning to it from the aggregate', async () => {
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const open = vi.fn<OpenLibrary>(async () => ({ ...library(), rootId: FIRST_ROOT }));
    const button = await mountSwitcher(open, FIRST_ROOT);
    await act(async () => {
      button.click();
    });
    expect(open).toHaveBeenCalledWith(FIRST_ROOT);
    expect(useLibraryStore.getState().rootId).toBe(FIRST_ROOT);
    expect(useLibraryStore.getState().status).toBe('ready');
  });

  it('still rejects a result if another root takes ownership during the load', async () => {
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    const replacement = '00000000-0000-4000-8000-000000000003';
    const button = await mountSwitcher(async () => {
      useLibraryStore.setState({ rootId: replacement, status: 'ready' });
      return library();
    });
    await act(async () => {
      button.click();
    });
    expect(useLibraryStore.getState().rootId).toBe(replacement);
    expect(useLibraryStore.getState().status).toBe('ready');
  });

  it('shows the pending switch and serializes repeated clicks during its load', async () => {
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    let complete!: (value: ReopenedLibrary) => void;
    const load = new Promise<ReopenedLibrary>((resolve) => {
      complete = resolve;
    });
    const open = vi.fn<OpenLibrary>(() => load);
    const button = await mountSwitcher(open);
    await act(async () => {
      button.click();
      button.click();
    });
    expect(open).toHaveBeenCalledExactlyOnceWith(SECOND_ROOT);
    expect(button.disabled).toBe(true);
    expect(button.textContent).toBe('Ouverture');
    expect(useLibraryStore.getState().status).toBe('selecting');
    await act(async () => {
      complete(library());
    });
    expect(button.disabled).toBe(false);
    expect(useLibraryStore.getState().rootId).toBe(SECOND_ROOT);
    expect(useLibraryStore.getState().status).toBe('ready');
  });

  it('ignores a successful load after the client hook has been unmounted', async () => {
    useLibraryStore.setState({ rootId: FIRST_ROOT, status: 'ready' });
    let complete!: (value: ReopenedLibrary) => void;
    const load = new Promise<ReopenedLibrary>((resolve) => {
      complete = resolve;
    });
    const button = await mountSwitcher(() => load);
    await act(async () => {
      button.click();
    });
    const beforeUnmount = useLibraryStore.getState();
    const root = mountedRoot;
    if (!root) throw new Error('Missing mounted hook');
    await act(async () => {
      root.unmount();
    });
    mountedRoot = null;
    await act(async () => {
      complete(library());
    });
    expect(useLibraryStore.getState()).toBe(beforeUnmount);
  });
});
