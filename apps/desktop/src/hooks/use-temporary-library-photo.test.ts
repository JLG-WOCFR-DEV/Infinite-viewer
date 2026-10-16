import type { BrowsePage, LayoutMode } from '@infinite-viewer/contracts';
import { DEFAULT_BROWSE_SORT, EMPTY_BROWSE_CLASSIFICATION_FILTER } from '@infinite-viewer/contracts';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { readBrowsePage } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import type { TemporaryLibraryPhotoSession } from '../temporary-library-photo';
import { useTemporaryLibraryPhotoRestore } from './use-temporary-library-photo';

const lifecycle = vi.hoisted(() => ({
  dependencies: null as readonly unknown[] | null,
  cleanup: undefined as (() => void) | undefined,
}));

vi.mock('react', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react')>()),
  useEffect: (setup: () => void | (() => void), dependencies: readonly unknown[]) => {
    if (lifecycle.dependencies?.every((value, index) => Object.is(value, dependencies[index]))) return;
    lifecycle.cleanup?.();
    lifecycle.dependencies = dependencies;
    lifecycle.cleanup = setup() ?? undefined;
  },
}));

vi.mock('../services/library-service', () => ({ readBrowsePage: vi.fn<typeof readBrowsePage>() }));

const libraryInitialState = useLibraryStore.getState();
const uiInitialState = useUiStore.getState();
const session: TemporaryLibraryPhotoSession = {
  catalogRevision: 1,
  windowOffset: 20,
  windowLimit: 2,
  total: 2,
  assets: [],
  selectedLocationKey: null,
  selectedLocationKeys: [],
  selectionAnchorLocationKey: null,
  orderedLocationKeys: [],
  filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
  collectionId: null,
  folderPrefix: 'trip',
  sort: DEFAULT_BROWSE_SORT,
};
const page: BrowsePage = { rootId: 'root', offset: 20, total: 0, assets: [] };

function PhotoRestoreProbe(layoutMode: LayoutMode): void {
  useTemporaryLibraryPhotoRestore(layoutMode);
}

function renderLayout(layoutMode: LayoutMode): void {
  useUiStore.setState({ layoutMode });
  PhotoRestoreProbe(layoutMode);
}

async function flushRestore(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

describe('temporary whole-library Photo restoration', () => {
  beforeEach(() => {
    vi.mocked(readBrowsePage).mockReset();
    useLibraryStore.setState({
      ...libraryInitialState,
      rootId: 'root',
      catalogRevision: 2,
      total: 100,
      temporaryLibraryPhoto: session,
    });
    renderLayout('focus');
  });

  afterEach(() => {
    lifecycle.cleanup?.();
    lifecycle.cleanup = undefined;
    lifecycle.dependencies = null;
    useLibraryStore.setState(libraryInitialState);
    useUiStore.setState(uiInitialState);
  });

  it('finishes restoring the filtered view when Grid changes to Canvas before its read completes', async () => {
    const request = Promise.withResolvers<BrowsePage>();
    vi.mocked(readBrowsePage).mockReturnValueOnce(request.promise);
    renderLayout('grid');
    renderLayout('canvas');
    request.resolve(page);
    await flushRestore();

    expect(readBrowsePage).toHaveBeenCalledExactlyOnceWith(
      'root',
      20,
      2,
      session.filter,
      null,
      session.sort,
      'trip',
    );
    expect(useLibraryStore.getState().temporaryLibraryPhoto).toBeNull();
    expect(useLibraryStore.getState().total).toBe(0);
    expect(useUiStore.getState().layoutMode).toBe('canvas');
  });

  it('ignores an in-flight restore when Photo is reopened, then restores on the next exit', async () => {
    const request = Promise.withResolvers<BrowsePage>();
    vi.mocked(readBrowsePage).mockReturnValueOnce(request.promise).mockResolvedValueOnce(page);
    renderLayout('grid');
    renderLayout('focus');
    request.resolve(page);
    await flushRestore();
    expect(useLibraryStore.getState().temporaryLibraryPhoto).toBe(session);
    expect(useLibraryStore.getState().total).toBe(100);

    renderLayout('grid');
    await flushRestore();
    expect(useLibraryStore.getState().temporaryLibraryPhoto).toBeNull();
    expect(useLibraryStore.getState().total).toBe(0);
  });

  it('keeps a newly opened library when an old restore completes', async () => {
    const request = Promise.withResolvers<BrowsePage>();
    vi.mocked(readBrowsePage).mockReturnValueOnce(request.promise);
    renderLayout('grid');
    useLibraryStore.setState({ rootId: 'other-root', temporaryLibraryPhoto: null, total: 42 });
    request.resolve(page);
    await flushRestore();
    expect(useLibraryStore.getState().rootId).toBe('other-root');
    expect(useLibraryStore.getState().total).toBe(42);
  });

  it('restores the captured view without I/O when the catalogue is unchanged', () => {
    useLibraryStore.setState({ catalogRevision: session.catalogRevision });
    renderLayout('grid');
    expect(readBrowsePage).not.toHaveBeenCalled();
    expect(useLibraryStore.getState().temporaryLibraryPhoto).toBeNull();
    expect(useLibraryStore.getState().total).toBe(session.total);
  });
});
