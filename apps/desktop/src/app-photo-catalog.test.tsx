// @vitest-environment jsdom
import type { BrowsePage, ViewerSessionPage } from '@infinite-viewer/contracts';
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from './app';
import { applyViewerSessionPage } from './hooks/use-viewer-session';
import * as library from './services/library-service';
import { useLibraryStore } from './stores/use-library-store';
import { useViewerStore } from './stores/use-viewer-store';
import { useUiStore } from './stores/use-ui-store';

// Keep the real App assembly and hooks; rendering chrome/GPU is outside this state boundary.
vi.mock('./components/application-frame', () => ({ ApplicationFrame: () => null }));
vi.mock('./components/application-close-dialog', () => ({ ApplicationCloseDialog: () => null }));
vi.mock('./components/board-documents', () => ({ BoardDocuments: () => null, BoardToolbar: () => null }));
vi.mock('./components/board-session-status', () => ({ BoardSessionStatus: () => null }));
vi.mock('./components/trash-history-panel', () => ({ TrashHistoryPanel: () => null }));
vi.mock('./components/application-context-status', () => ({ ApplicationContextStatus: () => null }));
vi.mock('./components/application-deferred-surfaces', () => ({ ApplicationDeferredSurfaces: () => null }));
vi.mock('./components/application-inspector', () => ({ ApplicationInspector: () => null }));
vi.mock('./components/application-status-bar', () => ({ ApplicationStatusBar: () => null }));
vi.mock('./components/application-toolbar', () => ({ ApplicationToolbar: () => null }));
vi.mock('./components/application-workspace', () => ({ ApplicationWorkspace: () => null }));
vi.mock('./components/library-sidebar', () => ({ LibrarySidebar: () => null }));
vi.mock('./components/spatial-view-dock', () => ({ SpatialViewDock: () => null }));
vi.mock('./components/viewport-region', () => ({ ViewportRegion: () => null }));
vi.mock('./services/library-service', async (importOriginal) => ({
  ...(await importOriginal<typeof library>()),
  readBrowsePage: vi.fn<typeof library.readBrowsePage>(),
}));

const sessionId = 'a1000000-0000-4000-8000-000000000001';
const itemId = 'a1000000-0000-4000-8000-000000000002';
const photo: ViewerSessionPage = {
  publicationRevision: 1,
  snapshot: {
    sessionId,
    sequence: 1,
    contentRevision: 1,
    contextKind: 'folder',
    mode: 'photo',
    requestedItemId: itemId,
    presentedItemId: itemId,
    total: 1,
    index: 0,
    orderReady: true,
    canPrevious: false,
    canNext: false,
    loading: 'ready',
  },
  items: [
    {
      rootId: sessionId,
      assetId: itemId,
      locationKey: itemId,
      layoutIndex: 0,
      relativePath: 'loop.apng',
      fileName: 'loop.apng',
      mediaType: 'image/apng',
      width: 8,
      height: 6,
      rating: 0,
      favorite: false,
      label: null,
      missing: false,
      geometryRevision: 0,
      quarterTurns: 0,
      straightenDegrees: 0,
      crop: null,
      previewCachePath: null,
      canvasRect: null,
    },
  ],
};
const emptyCatalogPage: BrowsePage = { rootId: sessionId, total: 0, offset: 0, assets: [] };
let root: Root;
let container: HTMLDivElement;

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  useLibraryStore.setState(useLibraryStore.getInitialState(), true);
  useViewerStore.setState(useViewerStore.getInitialState(), true);
  useUiStore.setState(useUiStore.getInitialState(), true);
  vi.mocked(library.readBrowsePage).mockReset().mockResolvedValue(emptyCatalogPage);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useLibraryStore.setState(useLibraryStore.getInitialState(), true);
  useViewerStore.setState(useViewerStore.getInitialState(), true);
  useUiStore.setState(useUiStore.getInitialState(), true);
  vi.unstubAllGlobals();
});

it.each(['before', 'after'] as const)(
  'keeps Photo items and selection when the session opens %s App mounts',
  async (when) => {
    if (when === 'before') applyViewerSessionPage(photo);
    await act(async () => root.render(createElement(App)));
    if (when === 'after') await act(async () => applyViewerSessionPage(photo));
    expect(useLibraryStore.getState().assets).toEqual(photo.items);
    expect(useLibraryStore.getState().selectedLocationKey).toBe(itemId);
    expect(useLibraryStore.getState().selectedLocationKeys).toEqual([itemId]);
    expect(useViewerStore.getState().snapshot).toEqual(photo.snapshot);
    expect(library.readBrowsePage).not.toHaveBeenCalled();
  },
);

it('still applies the catalog filter when a real library owns the application context', async () => {
  useLibraryStore.getState().setLibrary({
    rootId: sessionId,
    rootPath: 'Synthetic catalog',
    total: 1,
    offset: 0,
    assets: photo.items,
    issues: [],
    scanSummary: null,
  });
  await act(async () => root.render(createElement(App)));
  expect(library.readBrowsePage).toHaveBeenCalled();
  expect(useLibraryStore.getState().assets).toEqual([]);
  expect(useViewerStore.getState().snapshot).toBeNull();
});

it('keeps a newly opened Photo session when the previous catalog request completes late', async () => {
  const catalogId = 'a1000000-0000-4000-8000-000000000003';
  const pending = Promise.withResolvers<BrowsePage>();
  vi.mocked(library.readBrowsePage).mockReturnValue(pending.promise);
  useLibraryStore.getState().setLibrary({
    rootId: catalogId,
    rootPath: 'Synthetic catalog',
    total: 0,
    offset: 0,
    assets: [],
    issues: [],
    scanSummary: null,
  });
  await act(async () => root.render(createElement(App)));
  expect(library.readBrowsePage).toHaveBeenCalledOnce();
  await act(async () => applyViewerSessionPage(photo));
  await act(async () => pending.resolve({ ...emptyCatalogPage, rootId: catalogId }));
  expect(library.readBrowsePage).toHaveBeenCalledOnce();
  expect(useLibraryStore.getState().assets).toEqual(photo.items);
  expect(useLibraryStore.getState().selectedLocationKey).toBe(itemId);
  expect(useViewerStore.getState().snapshot).toEqual(photo.snapshot);
});
