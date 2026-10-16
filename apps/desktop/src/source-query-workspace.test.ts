import type {
  SourceQueryPage,
  SourceQueryPageRequest,
  SourceQuerySelection,
  BrowseAsset,
} from '@infinite-viewer/contracts';
import { sourceQueryReadFailure } from './source-query-error';
import { describe, expect, it, vi } from 'vitest';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from './source-query-workspace';
import type { SourceQueryResume } from './source-query-resume';

const id = (value: number) => `00000000-0000-4000-8000-${String(value).padStart(12, '0')}`;
const QUERY = id(90000),
  ROOT_A = id(90001),
  ROOT_B = id(90002);
function asset(index: number): BrowseAsset {
  return {
    assetId: id(index + 10000),
    rootId: index % 2 ? ROOT_A : ROOT_B,
    locationKey: id(index + 20000),
    layoutIndex: index,
    relativePath: `image${index}.png`,
    fileName: `image${index}.png`,
    mediaType: 'image/png',
    width: 8,
    height: 8,
    rating: 0,
    favorite: index % 2 === 0,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  };
}
function fixture(count = 5003) {
  let header = { queryId: QUERY, revision: 1, sourceIds: [ROOT_A, ROOT_B] };
  const all = Array.from({ length: count }, (_, index) => ({
    itemId: id(index + 30000),
    asset: asset(index),
  }));
  const visible = (request: Pick<SourceQueryPageRequest, 'filter' | 'sort'>) => {
    const rows = all.filter(
      (item) =>
        header.sourceIds.includes(item.asset.rootId) && (!request.filter.favoriteOnly || item.asset.favorite),
    );
    const sorted = request.sort.direction === 'desc' ? rows.toReversed() : rows;
    return sorted.map((item, layoutIndex) => ({ ...item, asset: { ...item.asset, layoutIndex } }));
  };
  const page = (request: SourceQueryPageRequest): SourceQueryPage => {
    const rows = visible(request);
    return {
      queryId: QUERY,
      revision: header.revision,
      offset: request.offset,
      total: rows.length,
      catalogTotal: all.length,
      items: rows.slice(request.offset, request.offset + request.limit),
    };
  };
  const selection = (
    request: Parameters<SourceQueryWorkspacePorts['selection']>[0],
  ): SourceQuerySelection => {
    const rows = visible(request);
    const order = new Map(rows.map((item, index) => [item.itemId, index]));
    const selected = request.selectedItemIds.filter((itemId) => order.has(itemId));
    let active =
      request.activeItemId && selected.includes(request.activeItemId)
        ? request.activeItemId
        : (selected[0] ?? null);
    if (!active && request.selectedItemIds.length && rows.length) {
      active = rows[Math.min(request.fallbackIndex ?? 0, rows.length - 1)]!.itemId;
      selected.push(active);
    }
    return {
      queryId: QUERY,
      revision: header.revision,
      total: rows.length,
      selectedItemIds: selected,
      activeItemId: active,
      activeIndex: active ? order.get(active)! : null,
      selectionAnchorItemId:
        request.selectionAnchorItemId && order.has(request.selectionAnchorItemId)
          ? request.selectionAnchorItemId
          : active,
    };
  };
  const ports = {
    selection: vi.fn<SourceQueryWorkspacePorts['selection']>(async (request) => selection(request)),
    create: vi.fn<SourceQueryWorkspacePorts['create']>(async () => header),
    read: vi.fn<SourceQueryWorkspacePorts['read']>(async () => header),
    page: vi.fn<SourceQueryWorkspacePorts['page']>(async (request) => page(request)),
    members: vi.fn<SourceQueryWorkspacePorts['members']>(async (_queryId, _revision, sourceIds) => {
      header = { ...header, revision: header.revision + 1, sourceIds: [...sourceIds] };
      return header;
    }),
    items: vi.fn<SourceQueryWorkspacePorts['items']>(async (request) => {
      const rows = new Map(visible(request).map((item) => [item.itemId, item.asset]));
      return request.itemIds.map((itemId) => {
        const found = rows.get(itemId);
        if (!found) throw new Error('missing item');
        return found;
      });
    }),
  };
  const workspace = new SourceQueryWorkspace(ports);
  return { workspace, ports, all, page, selection };
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

describe('source search activation and return ownership', () => {
  it('opens an off-page whole-source hit and restores the filtered view and multi-selection', async () => {
    const { workspace, ports } = fixture(600);
    await workspace.open([ROOT_A, ROOT_B]);
    const view = {
      filter: { minimumRating: null, favoriteOnly: true, label: null },
      sort: { field: 'name', direction: 'desc' },
    } as const;
    await workspace.setView(view);
    workspace.selectSet([id(30002), id(30004)]);
    const before = workspace.getSnapshot();
    const context = before.context!;
    expect(
      await workspace.activateSearchResult({
        itemId: id(30599),
        context,
        view: { filter: { ...view.filter, favoriteOnly: false }, sort: view.sort },
        wholeSources: true,
        contextTotal: 600,
        isCurrent: () => true,
      }),
    ).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(30599));
    expect(workspace.getSnapshot().returnView?.selectedItemIds).toEqual(
      before.selection.selectedLocationKeys,
    );
    expect(ports.page.mock.calls.at(-1)?.[0].limit).toBeLessThanOrEqual(5);
    expect(await workspace.restoreSearchView(() => true)).toBe(true);
    expect(workspace.getSnapshot().session.view).toEqual(view);
    expect(workspace.getSnapshot().selection).toEqual(before.selection);
    expect(workspace.getSnapshot().returnView).toBeNull();
  });

  it('refuses a hit after its input intent or query revision changes', async () => {
    const { workspace, ports, page } = fixture(600);
    await workspace.open([ROOT_A, ROOT_B]);
    const before = workspace.getSnapshot();
    const pending = deferred<SourceQueryPage>();
    ports.page.mockImplementationOnce(() => pending.promise);
    let current = true;
    const opening = workspace.activateSearchResult({
      itemId: id(30599),
      context: before.context!,
      view: before.session.view,
      wholeSources: false,
      contextTotal: 600,
      isCurrent: () => current,
    });
    await Promise.resolve();
    await Promise.resolve();
    current = false;
    pending.resolve(
      page({ queryId: QUERY, expectedRevision: 1, ...before.session.view, offset: 595, limit: 5 }),
    );
    expect(await opening).toBe(false);
    expect(workspace.getSnapshot().page).toBe(before.page);
    expect(workspace.getSnapshot().selection).toEqual(before.selection);
    expect(
      await workspace.activateSearchResult({
        itemId: id(30599),
        context: { ...before.context!, revision: 2 },
        view: before.session.view,
        wholeSources: false,
        contextTotal: 600,
        isCurrent: () => true,
      }),
    ).toBe(false);
  });

  it('drops removed identities from a complete restored selection', async () => {
    const { workspace, all } = fixture(10);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.selectSet([id(30002), id(30004)]);
    workspace.select(id(30004), 'activate');
    const before = workspace.getSnapshot();
    await workspace.activateSearchResult({
      itemId: id(30009),
      context: before.context!,
      view: before.session.view,
      wholeSources: true,
      contextTotal: 10,
      isCurrent: () => true,
    });
    all.splice(4, 1);
    expect(await workspace.restoreSearchView(() => true)).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([id(30002)]);
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(30002));
  });

  it('preserves the temporary Photo view and reports a failed return instead of clearing its bookmark', async () => {
    const { workspace, ports } = fixture(10);
    await workspace.open([ROOT_A, ROOT_B]);
    const before = workspace.getSnapshot();
    await workspace.activateSearchResult({
      itemId: id(30009),
      context: before.context!,
      view: before.session.view,
      wholeSources: true,
      contextTotal: 10,
      isCurrent: () => true,
    });
    const photo = workspace.getSnapshot();
    ports.page.mockRejectedValueOnce(new Error('Catalogue unavailable'));
    expect(await workspace.restoreSearchView(() => true)).toBe(false);
    expect(workspace.getSnapshot().page).toBe(photo.page);
    expect(workspace.getSnapshot().returnView).toBe(photo.returnView);
    expect(workspace.getSnapshot().selection).toEqual(photo.selection);
    expect(workspace.getSnapshot().error).toBe('Catalogue unavailable');
  });

  it('keeps a temporary return reference across a workspace restart', async () => {
    const { workspace, ports } = fixture(600);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.selectSet([id(30002), id(30004)]);
    const before = workspace.getSnapshot();
    await workspace.activateSearchResult({
      itemId: id(30599),
      context: before.context!,
      view: before.session.view,
      wholeSources: true,
      contextTotal: 600,
      isCurrent: () => true,
    });
    const bookmark: SourceQueryResume = {
      version: 1,
      queryId: QUERY,
      ...workspace.getSnapshot().session.view,
      activeItemId: id(30599),
      activeIndex: 599,
      pageOffset: 595,
      layout: 'focus',
      returnView: workspace.getSnapshot().returnView!,
    };
    const restored = new SourceQueryWorkspace(ports);
    expect(await restored.resume(bookmark)).toBe(true);
    expect(restored.getSnapshot().returnView).toEqual(bookmark.returnView);
    expect(await restored.restoreSearchView(() => true)).toBe(true);
    expect(restored.getSnapshot().selection).toEqual(before.selection);
  });
});

describe('source file action reconciliation', () => {
  it('preserves distinct locations of shared content when resolving file actions', async () => {
    const { workspace, all } = fixture(2);
    all[1] = { ...all[1]!, asset: { ...all[1]!.asset, assetId: all[0]!.asset.assetId } };
    await workspace.open([ROOT_A, ROOT_B]);
    const ids = all.map((item) => item.itemId);
    const files = await workspace.resolveLocations(ids);
    expect(files).toHaveLength(2);
    expect(files.map((item) => item.locationKey)).toEqual([id(20000), id(20001)]);
    expect(await workspace.resolveSelection(ids)).toHaveLength(1);
  });
  it('reconciles an off-page removed active file and retains every surviving selected member', async () => {
    const { workspace, ports, all } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    await workspace.navigateTo(4000);
    workspace.selectSet([id(30080), id(34000), id(34500)]);
    workspace.select(id(34000), 'activate');
    const complete = workspace.beginFileAction();
    all.splice(4000, 1);
    await ports.members(QUERY, 1, [ROOT_A, ROOT_B]);
    expect(await complete(true)).toBe('refreshed');
    expect(workspace.getSnapshot().selection).toEqual({
      selectedLocationKeys: [id(30080), id(34500)],
      selectedLocationKey: id(30080),
      selectionAnchorLocationKey: id(30080),
    });
    expect(workspace.getSnapshot().assets.some((item) => item.displayItemId === id(30080))).toBe(true);
    expect(workspace.getSnapshot().assets.length).toBeLessThanOrEqual(5);
  });
  it('ignores a mutation completion after another query replaces its original scope', async () => {
    const { workspace, ports } = fixture(3);
    await workspace.open([ROOT_A, ROOT_B]);
    const complete = workspace.beginFileAction();
    workspace.close();
    await workspace.open([ROOT_A]);
    workspace.select(id(30001));
    expect(await complete(true)).toBe('superseded');
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(30001));
    expect(ports.selection).not.toHaveBeenCalled();
  });
  it('keeps a direct user choice when a reconciliation response arrives late', async () => {
    const { workspace, ports, selection } = fixture(600);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(id(30002));
    const complete = workspace.beginFileAction();
    const pending = deferred<SourceQuerySelection>();
    ports.selection.mockImplementationOnce(() => pending.promise);
    const completing = complete(true);
    await vi.waitFor(() => expect(ports.selection).toHaveBeenCalledOnce());
    workspace.select(id(30020));
    pending.resolve(selection(ports.selection.mock.calls[0]![0]));
    expect(await completing).toBe('superseded');
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(30020));
  });
  it('reports an empty Photo only when its own current scope loses the final file', async () => {
    const { workspace, ports, all } = fixture(1);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(id(30000));
    const complete = workspace.beginFileAction();
    all.splice(0, 1);
    await ports.members(QUERY, 1, [ROOT_A, ROOT_B]);
    expect(await complete(true)).toBe('empty');
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([]);
    expect(workspace.getSnapshot().assets).toEqual([]);
  });
});

describe('production source query workspace', () => {
  const bookmark = (overrides: Partial<SourceQueryResume> = {}): SourceQueryResume => ({
    version: 1,
    queryId: QUERY,
    filter: { minimumRating: null, favoriteOnly: false, label: null },
    sort: { field: 'name', direction: 'asc' },
    activeItemId: id(30200),
    activeIndex: 200,
    pageOffset: 0,
    layout: 'focus',
    ...overrides,
  });
  it('restores all 5003 off-page selected identities, active target and anchor under the saved view', async () => {
    const { workspace, all } = fixture();
    const ids = all.map((item) => item.itemId);
    const saved = bookmark({
      selectedItemIds: ids,
      activeItemId: ids[5002]!,
      selectionAnchorItemId: ids[10]!,
      activeIndex: 5002,
      pageOffset: 4096,
      layout: 'grid',
      windowLimit: 512,
    });
    expect(await workspace.resume(saved)).toBe(true);
    expect(workspace.getSnapshot().selection).toEqual({
      selectedLocationKeys: ids,
      selectedLocationKey: ids[5002],
      selectionAnchorLocationKey: ids[10],
    });
    expect(workspace.getSnapshot().assets.length).toBeLessThanOrEqual(512);
  });
  it('reconciles removed members of a saved multi-selection without losing surviving off-page identities', async () => {
    const { workspace } = fixture(600);
    expect(
      await workspace.resume(
        bookmark({
          selectedItemIds: [id(30999), id(30599), id(30001)],
          activeItemId: id(30999),
          selectionAnchorItemId: id(30999),
          activeIndex: 599,
        }),
      ),
    ).toBe(true);
    expect(workspace.getSnapshot().selection).toEqual({
      selectedLocationKeys: [id(30599), id(30001)],
      selectedLocationKey: id(30599),
      selectionAnchorLocationKey: id(30599),
    });
  });
  it('rejects a saved selection if its window adopts a newer catalogue revision', async () => {
    const { workspace, ports, page } = fixture(600);
    ports.read.mockResolvedValueOnce({ queryId: QUERY, revision: 1, sourceIds: [ROOT_A, ROOT_B] });
    ports.read.mockResolvedValue({ queryId: QUERY, revision: 2, sourceIds: [ROOT_A, ROOT_B] });
    ports.page.mockImplementation(async (request) => ({
      ...page(request),
      revision: request.expectedRevision,
    }));
    expect(await workspace.resume(bookmark())).toBe(false);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([]);
    expect(workspace.getSnapshot().error).toBe('La sélection a changé pendant la reprise.');
    expect(workspace.getSnapshot().opening).toBe(false);
  });
  it('keeps an explicitly empty selection empty after restart', async () => {
    const { workspace } = fixture(600);
    expect(
      await workspace.resume(
        bookmark({
          selectedItemIds: [],
          activeItemId: null,
          activeIndex: null,
          selectionAnchorItemId: null,
          layout: 'grid',
          pageOffset: 512,
        }),
      ),
    ).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([]);
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBeNull();
  });
  it('resumes stable identity at its current global index with saved sort and filter beyond the first page', async () => {
    const { workspace, ports } = fixture();
    const saved = bookmark({
      filter: { minimumRating: null, favoriteOnly: true, label: null },
      sort: { field: 'name', direction: 'desc' },
    });
    expect(await workspace.resume(saved)).toBe(true);
    expect(ports.create).not.toHaveBeenCalled();
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(saved.activeItemId);
    expect(
      workspace.getSnapshot().assets.find((row) => row.displayItemId === saved.activeItemId)?.layoutIndex,
    ).toBe(2401);
    expect(ports.page).toHaveBeenLastCalledWith(
      expect.objectContaining({ offset: 2399, limit: 5, filter: saved.filter, sort: saved.sort }),
    );
    expect(workspace.getSnapshot().opening).toBe(false);
  });
  it('clamps a removed resume target to its saved ordinal without restoring removed sources', async () => {
    const { workspace, all } = fixture(3);
    expect(await workspace.resume(bookmark({ activeItemId: id(79999), activeIndex: 7000 }))).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(all[2]!.itemId);
  });
  it('does not let a late resume target replace a newly chosen view', async () => {
    const { workspace, ports, selection } = fixture(3);
    const target = deferred<SourceQuerySelection>();
    ports.selection.mockReturnValueOnce(target.promise);
    const resuming = workspace.resume(bookmark({ activeItemId: id(30000), activeIndex: 0 }));
    await vi.waitFor(() => expect(ports.selection).toHaveBeenCalled());
    const view = {
      filter: { minimumRating: null, favoriteOnly: true, label: null },
      sort: { field: 'name' as const, direction: 'asc' as const },
    };
    await workspace.setView(view);
    target.resolve(
      selection({
        expectedRevision: 1,
        ...bookmark(),
        selectedItemIds: [id(30000)],
        selectionAnchorItemId: id(30000),
        fallbackIndex: 0,
      }),
    );
    expect(await resuming).toBe(false);
    expect(workspace.getSnapshot().session.view).toEqual(view);
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBeNull();
    expect(workspace.getSnapshot().opening).toBe(false);
  });
  it('does not adopt a delayed resume window or saved selection after a direct user choice', async () => {
    const { workspace, ports, page } = fixture(600);
    const window = deferred<SourceQueryPage>();
    const original = ports.page.getMockImplementation()!;
    ports.page.mockImplementation((request) => (request.limit === 5 ? window.promise : original(request)));
    const resuming = workspace.resume(
      bookmark({
        activeItemId: id(30599),
        activeIndex: 599,
        selectedItemIds: [id(30001), id(30599)],
        selectionAnchorItemId: id(30001),
      }),
    );
    await vi.waitFor(() => expect(ports.page).toHaveBeenCalledTimes(2));
    workspace.select(id(30020));
    window.resolve(page({ expectedRevision: 1, ...bookmark(), offset: 595, limit: 5 }));
    expect(await resuming).toBe(false);
    expect(workspace.getSnapshot().page?.offset).toBe(0);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([id(30020)]);
  });
  it('keeps the query closed when resume resolution arrives after an explicit context change', async () => {
    const { workspace, ports, selection } = fixture(3);
    const target = deferred<SourceQuerySelection>();
    ports.selection.mockReturnValueOnce(target.promise);
    const resuming = workspace.resume(bookmark());
    await vi.waitFor(() => expect(ports.selection).toHaveBeenCalled());
    workspace.close();
    target.resolve(
      selection({
        expectedRevision: 1,
        ...bookmark(),
        selectedItemIds: [id(30000)],
        selectionAnchorItemId: id(30000),
        fallbackIndex: 0,
      }),
    );
    expect(await resuming).toBe(false);
    expect(workspace.getSnapshot().requested).toBe(false);
    expect(workspace.getSnapshot().assets).toEqual([]);
  });
  it('cancels a distant page when the user directly selects a resident image', async () => {
    const { workspace, ports, all, page } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    const delayed = deferred<SourceQueryPage>();
    ports.page.mockReturnValueOnce(delayed.promise);
    const pending = workspace.navigateTo(4000);
    await vi.waitFor(() => expect(ports.page).toHaveBeenCalledTimes(2));
    workspace.select(all[20]!.itemId);
    delayed.resolve(
      page({
        queryId: QUERY,
        expectedRevision: 1,
        ...workspace.getSnapshot().session.view,
        offset: 3998,
        limit: 5,
      }),
    );
    await pending;
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(all[20]!.itemId);
    expect(workspace.getSnapshot().page?.offset).toBe(0);
  });
  it('requires an acknowledgement for the current query view before native grid navigation', async () => {
    const { workspace } = fixture(3);
    await workspace.open([ROOT_A, ROOT_B]);
    const previous = workspace.getSnapshot().context;
    if (!previous) throw new Error('missing accepted context');
    workspace.acceptScene(previous);
    expect(workspace.getSnapshot().sceneReady).toBe(true);
    await workspace.setView({
      ...workspace.getSnapshot().session.view,
      sort: { field: 'name', direction: 'desc' },
    });
    expect(workspace.getSnapshot().sceneReady).toBe(false);
    workspace.acceptScene(previous);
    expect(workspace.getSnapshot().sceneReady).toBe(false);
    const current = workspace.getSnapshot().context;
    if (!current) throw new Error('missing current context');
    workspace.acceptScene(current);
    expect(workspace.getSnapshot().sceneReady).toBe(true);
  });
  it('keeps real catalogue identities beside display IDs and resolves selection beyond 5000 in bounded chunks', async () => {
    const { workspace, ports, all } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    expect(workspace.getSnapshot().assets[0]).toMatchObject({
      rootId: ROOT_B,
      locationKey: id(20000),
      displayItemId: id(30000),
    });
    expect(
      workspace.acceptOrder({
        targetHeight: 164,
        total: all.length,
        items: all.map((item, layoutIndex) => ({
          locationKey: item.itemId,
          assetId: item.asset.assetId,
          layoutIndex,
        })),
      }),
    ).toBe(true);
    workspace.selectAll();
    const result = await workspace.resolveSelection(workspace.getSnapshot().selection.selectedLocationKeys);
    expect(result).toHaveLength(5003);
    expect(ports.items.mock.calls.map(([request]) => request.itemIds.length)).toEqual([5000, 3]);
    expect(result[5002]?.rootId).toBe(ROOT_B);
    expect(result[5002]?.locationKey).toBe(id(25002));
  });
  it('loads a bounded Photo page at a global index outside the resident window', async () => {
    const { workspace, ports } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    await workspace.navigateTo(4000);
    expect(ports.page.mock.calls.at(-1)?.[0]).toMatchObject({ offset: 3998, limit: 5, queryId: QUERY });
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(34000));
    expect(workspace.getSnapshot().assets.find((item) => item.displayItemId === id(34000))?.locationKey).toBe(
      id(24000),
    );
  });
  it('retains the accepted query scene while loading and rejects a late page after close', async () => {
    const { workspace, ports } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    const accepted = workspace.getSnapshot().context;
    const pending = deferred<SourceQueryPage>();
    ports.page.mockImplementationOnce(() => pending.promise);
    const loading = workspace.load({ offset: 512, limit: 512 });
    await Promise.resolve();
    expect(workspace.getSnapshot().context).toBe(accepted);
    workspace.close();
    pending.resolve({ queryId: QUERY, revision: 1, offset: 512, total: 5003, catalogTotal: 5003, items: [] });
    await loading;
    expect(workspace.getSnapshot()).toMatchObject({
      requested: false,
      context: null,
      assets: [],
      page: null,
    });
  });
  it('does not let a pending distant navigation replace a newer resident Photo', async () => {
    const { workspace, ports, page } = fixture();
    await workspace.open([ROOT_A, ROOT_B]);
    const pending = deferred<SourceQueryPage>();
    ports.page.mockImplementationOnce(() => pending.promise);
    const first = workspace.navigateTo(4000);
    await Promise.resolve();
    await workspace.navigateTo(20);
    const request = ports.page.mock.calls.at(-1)?.[0];
    if (!request) throw new Error('missing pending request');
    pending.resolve(page(request));
    await first;
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(id(30020));
    expect(workspace.getSnapshot().page?.offset).toBe(0);
    expect(workspace.getSnapshot().assets.some((entry) => entry.displayItemId === id(30020))).toBe(true);
  });
  it('does not install a same-sized grid from another scope and reconciles removal from native global order', async () => {
    const { workspace, all } = fixture(3);
    await workspace.open([ROOT_A, ROOT_B]);
    const items = all.map((item, layoutIndex) => ({
      locationKey: item.itemId,
      assetId: item.asset.assetId,
      layoutIndex,
    }));
    expect(
      workspace.acceptOrder({
        targetHeight: 164,
        total: 3,
        items: items.map((item) => ({ ...item, locationKey: ROOT_A })),
      }),
    ).toBe(false);
    expect(workspace.acceptOrder({ targetHeight: 164, total: 3, items })).toBe(true);
    workspace.select(id(30001));
    await workspace.refreshSources([ROOT_B]);
    const remaining = [items[0]!, { ...items[2]!, layoutIndex: 1 }];
    expect(workspace.acceptOrder({ targetHeight: 164, total: 2, items: remaining })).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).not.toContain(id(30001));
  });
  it('keeps the requested view visible after an admission failure and permits explicit retry', async () => {
    const { workspace, ports } = fixture(3);
    ports.create.mockRejectedValueOnce(new Error('admission failed'));
    await workspace.open([ROOT_A, ROOT_B]);
    expect(workspace.getSnapshot()).toMatchObject({
      requested: true,
      opening: false,
      error: 'admission failed',
      context: null,
    });
    await workspace.open([ROOT_A, ROOT_B]);
    expect(workspace.getSnapshot().context?.queryId).toBe(QUERY);
  });
});

it('does not clear an explicitly opened source context after a late missing-query restoration failure', async () => {
  const { workspace, ports } = fixture(2);
  const delayed = Promise.withResolvers<Awaited<ReturnType<SourceQueryWorkspacePorts['read']>>>();
  ports.read.mockImplementationOnce(() => delayed.promise);
  const restoring = workspace.resume({
    version: 1,
    queryId: QUERY,
    filter: { minimumRating: null, favoriteOnly: false, label: null },
    sort: { field: 'name', direction: 'asc' },
    activeItemId: null,
    activeIndex: null,
    pageOffset: 0,
    layout: 'grid',
  });
  await workspace.open([ROOT_A, ROOT_B]);
  delayed.reject(sourceQueryReadFailure(QUERY, `source query ${QUERY} does not exist`));
  expect(await restoring).toBe(false);
  expect(workspace.getSnapshot()).toMatchObject({ requested: true, opening: false, error: null });
  expect(workspace.getSnapshot().assets).toHaveLength(2);
});
