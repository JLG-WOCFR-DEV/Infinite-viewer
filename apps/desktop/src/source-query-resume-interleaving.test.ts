import { describe, expect, it, vi } from 'vitest';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from './source-query-workspace';
import { SourceQueryResumeWriter, restoreSourceQueryWorkspace } from './source-query-resume-controller';
import type { SourceQueryResume } from './source-query-resume';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ROOT = '00000000-0000-4000-8000-000000000002';
const ids = Array.from(
  { length: 600 },
  (_, index) => `00000000-0000-4000-8000-${String(index + 100).padStart(12, '0')}`,
);
const bookmark: SourceQueryResume = {
  version: 1,
  queryId: QUERY,
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'asc' },
  activeItemId: ids[599]!,
  activeIndex: 599,
  pageOffset: 595,
  windowLimit: 5,
  selectedItemIds: ids,
  selectionAnchorItemId: ids[0]!,
  layout: 'focus',
};
function signal() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
type Stage = 'read' | 'selection' | 'focus-page';
function fixture(stage: Stage) {
  let revision = 7;
  let order = [...ids];
  let claimed = false;
  let failSelection = false;
  const entered = signal(),
    released = signal();
  async function hold<T>(at: Stage, result: T): Promise<T> {
    if (stage === at && !claimed) {
      claimed = true;
      entered.resolve();
      await released.promise;
    }
    return result;
  }
  const asset = (id: string, index: number) => ({
    assetId: id,
    rootId: ROOT,
    locationKey: id,
    layoutIndex: index,
    relativePath: `image-${index}.png`,
    fileName: `image-${index}.png`,
    mediaType: 'image/png',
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
  });
  const ports: SourceQueryWorkspacePorts = {
    read: async () => hold('read', { queryId: QUERY, revision, sourceIds: [ROOT] }),
    create: async () => ({ queryId: QUERY, revision, sourceIds: [ROOT] }),
    members: async () => ({ queryId: QUERY, revision, sourceIds: [ROOT] }),
    page: async (request) => {
      if (request.expectedRevision !== revision) throw new Error('stale native page revision');
      const result = {
        queryId: QUERY,
        revision,
        offset: request.offset,
        total: 600,
        catalogTotal: 600,
        items: order
          .slice(request.offset, request.offset + request.limit)
          .map((id, index) => ({ itemId: id, asset: asset(id, request.offset + index) })),
      };
      return request.limit === 5 ? hold('focus-page', result) : result;
    },
    selection: vi.fn<SourceQueryWorkspacePorts['selection']>(async (request) => {
      if (request.expectedRevision !== revision) throw new Error('stale native selection revision');
      if (failSelection) throw new Error('native selection unavailable');
      return hold('selection', {
        queryId: QUERY,
        revision,
        total: 600,
        selectedItemIds: request.selectedItemIds,
        activeItemId: request.activeItemId,
        activeIndex: request.activeItemId ? order.indexOf(request.activeItemId) : null,
        selectionAnchorItemId: request.selectionAnchorItemId,
      });
    }),
    items: async (request) => request.itemIds.map((id) => asset(id, order.indexOf(id))),
  };
  const workspace = new SourceQueryWorkspace(ports);
  const complete = vi.fn<(layout: 'grid' | 'focus') => void>();
  const start = () =>
    restoreSourceQueryWorkspace({
      workspace,
      isCurrent: () => true,
      read: () => bookmark,
      prepare: async () => true,
      complete,
    });
  return {
    workspace,
    complete,
    start,
    entered: entered.promise,
    release: released.resolve,
    ports,
    advance() {
      revision += 1;
      order = [...ids.slice(0, 598), ids[599]!, ids[598]!];
    },
    failSelection() {
      failSelection = true;
    },
  };
}

describe('source resume with background refresh and user intent', () => {
  it.each(['read', 'selection', 'focus-page'] as const)(
    'restores the saved Photo after a refresh during %s',
    async (stage) => {
      const test = fixture(stage);
      const pending = test.start();
      await test.entered;
      test.advance();
      await test.workspace.refresh();
      test.release();
      expect(await pending).toBe(true);
      expect(test.complete).toHaveBeenCalledExactlyOnceWith('focus');
      const state = test.workspace.getSnapshot();
      expect(state.context?.revision).toBe(8);
      expect(state.selection).toEqual({
        selectedLocationKeys: ids,
        selectedLocationKey: ids[599],
        selectionAnchorLocationKey: ids[0],
      });
      expect(state.assets.find((asset) => asset.displayItemId === ids[599])?.layoutIndex).toBe(598);
    },
  );

  it.each(
    (['selection', 'focus-page'] as const).flatMap((stage) =>
      (
        ['select', 'set', 'move', 'boundary', 'active', 'active-boundary', 'all', 'view', 'close'] as const
      ).map((intent) => ({ stage, intent })),
    ),
  )('leaves a newer user $intent in control during $stage', async ({ intent, stage }) => {
    const test = fixture(stage);
    const pending = test.start();
    await test.entered;
    if (intent === 'select') test.workspace.select(ids[1]!);
    if (intent === 'set') test.workspace.selectSet([ids[1]!, ids[2]!]);
    if (intent === 'active') test.workspace.moveActive(1);
    if (intent === 'active-boundary') test.workspace.moveActiveBoundary('last');
    if (intent === 'all') test.workspace.selectAll();
    if (intent === 'move') test.workspace.moveSelection(1, false);
    if (intent === 'boundary') test.workspace.moveBoundary('last', false);
    if (intent === 'view')
      await test.workspace.setView({
        sort: bookmark.sort,
        filter: { ...bookmark.filter, favoriteOnly: true },
      });
    if (intent === 'close') test.workspace.close();
    const requested = test.workspace.getSnapshot();
    test.release();
    expect(await pending).toBe(false);
    expect(test.complete).not.toHaveBeenCalled();
    expect(test.workspace.getSnapshot().selection).toEqual(requested.selection);
    expect(test.workspace.getSnapshot().session.view).toEqual(requested.session.view);
    expect(test.workspace.getSnapshot().requested).toBe(requested.requested);
    expect(test.workspace.getSnapshot().page).toEqual(requested.page);
    expect(test.workspace.getSnapshot().opening).toBe(false);
  });

  it('reconciles an advanced revision discovered while loading the Photo window', async () => {
    const test = fixture('selection');
    const pending = test.start();
    await test.entered;
    test.advance();
    test.release();
    expect(await pending).toBe(true);
    expect(test.ports.selection).toHaveBeenCalledTimes(2);
    expect(test.complete).toHaveBeenCalledExactlyOnceWith('focus');
    expect(
      test.workspace.getSnapshot().assets.find((asset) => asset.displayItemId === ids[599])?.layoutIndex,
    ).toBe(598);
  });

  it('waits for an in-flight refresh before reconciling the saved selection', async () => {
    const test = fixture('selection');
    const pending = test.start();
    await test.entered;
    const refreshRead = signal();
    const read = test.ports.read;
    vi.spyOn(test.ports, 'read').mockImplementationOnce(async (queryId) => {
      await refreshRead.promise;
      return read(queryId);
    });
    test.advance();
    const refreshing = test.workspace.refresh();
    test.release();
    await Promise.resolve();
    expect(test.workspace.getSnapshot().session.loading).toBe(true);
    expect(test.complete).not.toHaveBeenCalled();
    refreshRead.resolve();
    await refreshing;
    expect(await pending).toBe(true);
    expect(test.complete).toHaveBeenCalledExactlyOnceWith('focus');
  });

  it('does not cancel restoration for a native scene echo', async () => {
    const test = fixture('selection');
    const pending = test.start();
    await test.entered;
    test.workspace.acceptScene(test.workspace.getSnapshot().context!);
    test.release();
    expect(await pending).toBe(true);
    expect(test.complete).toHaveBeenCalledExactlyOnceWith('focus');
  });

  it('does not attach a delayed resume failure to a newly opened context', async () => {
    const test = fixture('read');
    test.release();
    const selectionEntered = signal(),
      selectionReleased = signal();
    vi.mocked(test.ports.selection).mockImplementation(async () => {
      selectionEntered.resolve();
      await selectionReleased.promise;
      throw new Error('obsolete native error');
    });
    const pending = test.start();
    await selectionEntered.promise;
    await test.workspace.open([ROOT]);
    selectionReleased.resolve();
    expect(await pending).toBe(false);
    expect(test.workspace.getSnapshot()).toMatchObject({ error: null, opening: false, requested: true });
    expect(test.complete).not.toHaveBeenCalled();
  });

  it('does not complete Photo after a user choice at the restored snapshot boundary', async () => {
    const test = fixture('read');
    test.release();
    test.workspace.subscribe(() => {
      const state = test.workspace.getSnapshot();
      if (!state.opening && state.selection.selectedLocationKey === ids[599])
        test.workspace.select(ids[598]!);
    });
    expect(await test.start()).toBe(false);
    expect(test.workspace.getSnapshot().selection.selectedLocationKey).toBe(ids[598]);
    expect(test.complete).not.toHaveBeenCalled();
  });

  it('keeps the saved bookmark after an unsuccessful restore followed by a watch refresh', async () => {
    const test = fixture('read');
    test.release();
    test.failSelection();
    let restoring = true;
    const write = vi.fn<(value: SourceQueryResume | null) => void>();
    const writer = new SourceQueryResumeWriter(write);
    test.workspace.subscribe(() => writer.save(test.workspace, 'grid', restoring));
    expect(await test.start()).toBe(false);
    restoring = false;
    writer.save(test.workspace, 'grid', restoring);
    await test.workspace.refresh();
    expect(write).not.toHaveBeenCalled();
  });

  it.each([
    {
      name: 'selection',
      apply: async (workspace: SourceQueryWorkspace) => workspace.select(ids[1]!),
      expected: expect.objectContaining({ activeItemId: ids[1], layout: 'grid' }),
    },
    {
      name: 'view',
      apply: async (workspace: SourceQueryWorkspace) =>
        workspace.setView({ sort: bookmark.sort, filter: { ...bookmark.filter, favoriteOnly: true } }),
      expected: expect.objectContaining({ filter: { ...bookmark.filter, favoriteOnly: true } }),
    },
    { name: 'close', apply: async (workspace: SourceQueryWorkspace) => workspace.close(), expected: null },
  ])('permits saving a deliberate $name after a failed restoration', async ({ apply, expected }) => {
    const test = fixture('read');
    test.release();
    test.failSelection();
    let restoring = true;
    const write = vi.fn<(value: SourceQueryResume | null) => void>();
    const writer = new SourceQueryResumeWriter(write);
    test.workspace.subscribe(() => writer.save(test.workspace, 'grid', restoring));
    expect(await test.start()).toBe(false);
    restoring = false;
    writer.save(test.workspace, 'grid', false);
    await test.workspace.refresh();
    expect(write).not.toHaveBeenCalled();
    await apply(test.workspace);
    expect(write).toHaveBeenLastCalledWith(expected);
  });

  it('bounds reconciliation when watch refreshes keep superseding every response', async () => {
    const test = fixture('read');
    test.release();
    const selection = test.ports.selection;
    vi.mocked(selection).mockImplementation(async (request) => {
      await test.workspace.refresh();
      return {
        queryId: QUERY,
        revision: request.expectedRevision,
        total: 600,
        selectedItemIds: request.selectedItemIds,
        activeItemId: request.activeItemId,
        activeIndex: 599,
        selectionAnchorItemId: request.selectionAnchorItemId,
      };
    });
    expect(await test.start()).toBe(false);
    expect(vi.mocked(selection).mock.calls.length).toBeGreaterThan(0);
    expect(vi.mocked(selection).mock.calls.length).toBeLessThanOrEqual(3);
    expect(test.workspace.getSnapshot().opening).toBe(false);
    expect(test.workspace.getSnapshot().error).not.toBeNull();
    expect(test.complete).not.toHaveBeenCalled();
  });
});
