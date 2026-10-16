import { afterEach, describe, expect, it, vi } from 'vitest';

import { useLibraryStore } from '../stores/use-library-store';
import { applyLibraryWatchRescan } from './use-library-watch-refresh';
import { RECENT_LIBRARIES_REFRESH_EVENT } from './use-library-switcher';

const ROOT = '00000000-0000-4000-8000-000000000001';
const event = {
  rootId: ROOT,
  watchId: '00000000-0000-4000-8000-000000000002',
  snapshotRevision: 1,
  changedPathCount: 0,
  overflowRescan: true,
  discoveredCount: 2,
  catalogTotal: 3,
  removedLocationCount: 0,
  error: null,
};

afterEach(() => {
  useLibraryStore.setState(useLibraryStore.getInitialState());
  vi.unstubAllGlobals();
});

describe('source watcher catalogue refresh', () => {
  it('refreshes source availability after a valid watcher failure without reconciling catalogue rows', () => {
    const target = new EventTarget();
    vi.stubGlobal('window', target);
    const refreshed = vi.fn<() => void>();
    target.addEventListener(RECENT_LIBRARIES_REFRESH_EVENT, refreshed);
    useLibraryStore
      .getState()
      .setLibrary({ rootId: ROOT, rootPath: 'source', total: 3, offset: 0, assets: [], issues: [] });
    const before = useLibraryStore.getState();
    applyLibraryWatchRescan({ ...event, catalogTotal: null, error: 'Source inaccessible' });
    expect(refreshed).toHaveBeenCalledOnce();
    expect(useLibraryStore.getState()).toBe(before);
    applyLibraryWatchRescan({ ...event, catalogTotal: -1 });
    expect(refreshed).toHaveBeenCalledOnce();
  });

  it('retains the catalogue total when a direct rescan observes fewer images than are already indexed', () => {
    useLibraryStore
      .getState()
      .setLibrary({ rootId: ROOT, rootPath: 'source', total: 3, offset: 0, assets: [], issues: [] });
    const revision = useLibraryStore.getState().catalogRevision;
    applyLibraryWatchRescan(event);
    expect(useLibraryStore.getState().catalogTotal).toBe(3);
    expect(useLibraryStore.getState().catalogRevision).toBe(revision + 1);
  });

  it('does not replace another source with an unrelated watcher result', () => {
    useLibraryStore
      .getState()
      .setLibrary({ rootId: 'other', rootPath: 'other', total: 7, offset: 0, assets: [], issues: [] });
    const before = useLibraryStore.getState();
    applyLibraryWatchRescan(event);
    expect(useLibraryStore.getState()).toEqual(before);
  });

  it.each([
    { ...event, catalogTotal: null, error: 'Volume indisponible' },
    { ...event, catalogTotal: null },
    { ...event, catalogTotal: -1 },
    { ...event, catalogTotal: undefined },
  ])('preserves the catalogue on a failed or malformed watcher result %#', (payload) => {
    useLibraryStore
      .getState()
      .setLibrary({ rootId: ROOT, rootPath: 'source', total: 3, offset: 0, assets: [], issues: [] });
    const before = useLibraryStore.getState();
    applyLibraryWatchRescan(payload);
    expect(useLibraryStore.getState()).toBe(before);
  });
});
