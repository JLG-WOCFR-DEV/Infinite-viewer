// @vitest-environment jsdom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { sourceQueryReadFailure } from '../source-query-error';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from '../source-query-workspace';
import { SOURCE_QUERY_RESUME_KEY, type SourceQueryResume } from '../source-query-resume';
import { openLastLibrary } from '../services/library-service';
import { readViewerSnapshot } from '../services/viewer-service';
import { useUiStore } from '../stores/use-ui-store';
import { useSourceQueryResume } from './use-source-query-resume';

vi.mock('../services/library-service', () => ({ openLastLibrary: vi.fn<typeof openLastLibrary>() }));
vi.mock('../services/viewer-service', () => ({ readViewerSnapshot: vi.fn<typeof readViewerSnapshot>() }));
const id = 'd0000000-0000-4000-8000-000000000001';
const saved: SourceQueryResume = {
  version: 1,
  queryId: id,
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'asc' },
  activeItemId: null,
  activeIndex: null,
  pageOffset: 0,
  layout: 'grid',
};
let root: Root;
let container: HTMLDivElement;
let workspace: SourceQueryWorkspace;
let ports: SourceQueryWorkspacePorts;
const canRestore = () => true;
function Surface() {
  useSourceQueryResume(workspace, canRestore);
  return null;
}
async function mount() {
  await act(async () => root.render(createElement(Surface)));
}
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.spyOn(console, 'debug').mockImplementation(() => undefined);
  localStorage.clear();
  localStorage.setItem(SOURCE_QUERY_RESUME_KEY, JSON.stringify(saved));
  useUiStore.getState().setLayoutMode('grid');
  ports = {
    create: vi.fn<SourceQueryWorkspacePorts['create']>(),
    read: vi.fn<SourceQueryWorkspacePorts['read']>(),
    page: vi.fn<SourceQueryWorkspacePorts['page']>(),
    members: vi.fn<SourceQueryWorkspacePorts['members']>(),
    selection: vi.fn<SourceQueryWorkspacePorts['selection']>(),
    items: vi.fn<SourceQueryWorkspacePorts['items']>(),
  };
  workspace = new SourceQueryWorkspace(ports);
  vi.mocked(readViewerSnapshot).mockResolvedValue(null);
  vi.mocked(openLastLibrary).mockRejectedValue(new Error('temporary catalogue failure'));
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  workspace.dispose();
  container.remove();
  localStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
it('preserves the saved bookmark after source-watch preparation fails and later chrome changes', async () => {
  await mount();
  expect(openLastLibrary).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot().requested).toBe(false);
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
  await act(async () => useUiStore.getState().setLayoutMode('canvas'));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
});
it('preserves the bookmark when chrome changes while preparation is still pending', async () => {
  const pending = Promise.withResolvers<null>();
  vi.mocked(openLastLibrary).mockReturnValue(pending.promise);
  await mount();
  expect(openLastLibrary).toHaveBeenCalledOnce();
  await act(async () => useUiStore.getState().setLayoutMode('canvas'));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
  await act(async () => pending.reject(new Error('temporary catalogue failure')));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
});

function readyQuery(queryId = id) {
  const header = { queryId, revision: 1, sourceIds: [id] };
  vi.mocked(ports.create).mockResolvedValue(header);
  vi.mocked(ports.read).mockResolvedValue(header);
  vi.mocked(ports.page).mockImplementation(async (request) => ({
    queryId,
    revision: 1,
    offset: request.offset,
    total: 0,
    catalogTotal: 0,
    items: [],
  }));
  vi.mocked(ports.selection).mockResolvedValue({
    queryId,
    revision: 1,
    total: 0,
    selectedItemIds: [],
    activeItemId: null,
    activeIndex: null,
    selectionAnchorItemId: null,
  });
  return header;
}
it('still clears a bookmark on an explicit departure after failed preparation', async () => {
  await mount();
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
  await act(async () => workspace.close());
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBeNull();
});
it('persists an explicit new source before older startup preparation finishes', async () => {
  const queryId = 'd0000000-0000-4000-8000-000000000002';
  readyQuery(queryId);
  const pending = Promise.withResolvers<null>();
  vi.mocked(openLastLibrary).mockReturnValue(pending.promise);
  await mount();
  await act(async () => workspace.open([id]));
  const current = localStorage.getItem(SOURCE_QUERY_RESUME_KEY);
  expect(current).toContain(queryId);
  await act(async () => pending.resolve(null));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(current);
  expect(workspace.getSnapshot().context?.queryId).toBe(queryId);
});
it('persists only after successful restoration and leaves teardown unchanged', async () => {
  readyQuery();
  vi.mocked(openLastLibrary).mockResolvedValue(null);
  const writes = vi.spyOn(Storage.prototype, 'setItem');
  await mount();
  expect(workspace.getSnapshot()).toMatchObject({ requested: true, opening: false, error: null });
  expect(writes).toHaveBeenCalledOnce();
  const current = localStorage.getItem(SOURCE_QUERY_RESUME_KEY);
  expect(current).toContain(id);
  await act(async () => root.unmount());
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(current);
});
it('retires only a definitively obsolete native query', async () => {
  readyQuery();
  vi.mocked(openLastLibrary).mockResolvedValue(null);
  vi.mocked(ports.read).mockRejectedValue(sourceQueryReadFailure(id, `source query ${id} does not exist`));
  await mount();
  expect(workspace.getSnapshot().requested).toBe(false);
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBeNull();
});
it('preserves a bookmark across a transient query error and a later background refresh', async () => {
  readyQuery();
  vi.mocked(openLastLibrary).mockResolvedValue(null);
  vi.mocked(ports.read).mockRejectedValueOnce(new Error('temporary read failure'));
  await mount();
  await act(async () => workspace.refresh());
  await act(async () => useUiStore.getState().setLayoutMode('canvas'));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
});
it('preserves the original bookmark if return to its saved Grid fails after Photo restoration', async () => {
  const header = readyQuery();
  vi.mocked(openLastLibrary).mockResolvedValue(null);
  vi.mocked(ports.read).mockResolvedValueOnce(header).mockRejectedValueOnce(new Error('grid unavailable'));
  const bookmark: SourceQueryResume = {
    ...saved,
    layout: 'focus',
    returnView: {
      filter: { ...saved.filter, favoriteOnly: true },
      sort: saved.sort,
      activeItemId: null,
      selectedItemIds: [],
      selectionAnchorItemId: null,
      activeIndex: null,
      pageOffset: 0,
    },
  };
  localStorage.setItem(SOURCE_QUERY_RESUME_KEY, JSON.stringify(bookmark));
  await mount();
  expect(workspace.getSnapshot().error).toBe('grid unavailable');
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(bookmark));
  await act(async () => useUiStore.getState().setLayoutMode('canvas'));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(bookmark));
});
it('does not erase storage after a temporary read denial', async () => {
  vi.spyOn(Storage.prototype, 'getItem').mockImplementationOnce(() => {
    throw new Error('temporary storage denial');
  });
  await mount();
  expect(openLastLibrary).not.toHaveBeenCalled();
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
});
it('does not write after unmount when preparation resolves late', async () => {
  const pending = Promise.withResolvers<null>();
  vi.mocked(openLastLibrary).mockReturnValue(pending.promise);
  await mount();
  await act(async () => root.unmount());
  await act(async () => pending.reject(new Error('temporary catalogue failure')));
  expect(localStorage.getItem(SOURCE_QUERY_RESUME_KEY)).toBe(JSON.stringify(saved));
});
