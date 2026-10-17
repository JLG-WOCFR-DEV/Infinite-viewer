import { sourceQueryReadFailure } from './source-query-error';
import { Effect } from 'effect';
import { describe, expect, it, vi } from 'vitest';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from './source-query-workspace';
import { SOURCE_QUERY_RESUME_KEY, type SourceQueryResume } from './source-query-resume';
import {
  SourceQueryResumeWriter,
  restoreSourceQueryWorkspace,
  type SourceQueryRestoreAttempt,
} from './source-query-resume-controller';
import {
  readSourceQueryResume,
  writeSourceQueryResume,
  type SourceQueryResumeStorage,
} from './services/source-query-resume-service';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ROOT = '00000000-0000-4000-8000-000000000002';
const ITEM = '00000000-0000-4000-8000-000000000003';
const saved: SourceQueryResume = {
  version: 1,
  queryId: QUERY,
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'desc' },
  activeItemId: ITEM,
  activeIndex: 0,
  pageOffset: 0,
  layout: 'focus',
};
function fixture(emptyUnfiltered = false, readFailure?: Error) {
  const header = { queryId: QUERY, revision: 7, sourceIds: [ROOT] };
  const asset = {
    assetId: ROOT,
    rootId: ROOT,
    locationKey: ROOT,
    layoutIndex: 0,
    relativePath: 'image.png',
    fileName: 'image.png',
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
  };
  const ports: SourceQueryWorkspacePorts = {
    selection: vi.fn<SourceQueryWorkspacePorts['selection']>(async (request) => {
      const empty = emptyUnfiltered && !request.filter.favoriteOnly;
      const active = !empty && request.selectedItemIds.length ? ITEM : null;
      return {
        queryId: QUERY,
        revision: 7,
        total: empty ? 0 : 1,
        selectedItemIds: active ? [active] : [],
        activeItemId: active,
        activeIndex: active ? 0 : null,
        selectionAnchorItemId: active,
      };
    }),
    create: vi.fn<SourceQueryWorkspacePorts['create']>(async () => header),
    read: vi.fn<SourceQueryWorkspacePorts['read']>(async () => {
      if (readFailure) throw readFailure;
      return header;
    }),
    members: vi.fn<SourceQueryWorkspacePorts['members']>(async () => header),
    page: vi.fn<SourceQueryWorkspacePorts['page']>(async (request) => ({
      queryId: QUERY,
      revision: 7,
      offset: 0,
      total: emptyUnfiltered && !request.filter.favoriteOnly ? 0 : 1,
      catalogTotal: 1,
      items: emptyUnfiltered && !request.filter.favoriteOnly ? [] : [{ itemId: ITEM, asset }],
    })),
    items: vi.fn<SourceQueryWorkspacePorts['items']>(async () => [asset]),
  };
  return new SourceQueryWorkspace(ports);
}
function storage(value: string | null = null): SourceQueryResumeStorage {
  return {
    getItem: vi.fn<SourceQueryResumeStorage['getItem']>(() => value),
    setItem: vi.fn<SourceQueryResumeStorage['setItem']>(),
    removeItem: vi.fn<SourceQueryResumeStorage['removeItem']>(),
  };
}

describe('source query resume storage', () => {
  it('validates the signet and excludes paths or arbitrary payloads before writing', () => {
    const disk = storage();
    const input = { ...saved, rootPath: 'private-library', assets: ['pixels'] };
    Effect.runSync(writeSourceQueryResume(disk, input));
    expect(disk.setItem).toHaveBeenCalledWith(SOURCE_QUERY_RESUME_KEY, JSON.stringify(saved));
    expect(Effect.runSync(readSourceQueryResume(storage(JSON.stringify(saved))))).toEqual(saved);
  });
  it.each([
    'invalid-json',
    JSON.stringify({ ...saved, version: 2 }),
    JSON.stringify({ ...saved, queryId: 'path' }),
    JSON.stringify({ ...saved, activeIndex: -1 }),
  ])('ignores an invalid saved signet %s', (value) => {
    expect(Effect.runSync(readSourceQueryResume(storage(value)))).toBeNull();
  });
  it('keeps unavailable storage outside the startup failure path', () => {
    const disk = storage();
    vi.mocked(disk.getItem).mockImplementation(() => {
      throw new Error('storage disabled');
    });
    expect(Effect.runSync(readSourceQueryResume(disk))).toBeNull();
  });
});

describe('source query resume ownership', () => {
  it('leaves home and clears only the obsolete signet when its native query no longer exists', async () => {
    const cause = `source query ${QUERY} does not exist`;
    const workspace = fixture(false, sourceQueryReadFailure(QUERY, cause));
    const write = vi.fn<(bookmark: SourceQueryResume | null) => void>();
    const writer = new SourceQueryResumeWriter(write);
    workspace.subscribe(() => writer.save(workspace, 'grid', true));
    const complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        read: () => saved,
        prepare: async () => true,
        complete,
      }),
    ).toBe(false);
    expect(workspace.getSnapshot()).toMatchObject({
      requested: false,
      opening: false,
      assets: [],
      error: null,
    });
    expect(write).toHaveBeenLastCalledWith(null);
    expect(complete).not.toHaveBeenCalled();
  });

  it.each(['database is locked', `source query ${ROOT} does not exist`])(
    'retains the signet and recoverable context for %s',
    async (cause) => {
      const workspace = fixture(false, sourceQueryReadFailure(QUERY, cause));
      const write = vi.fn<(bookmark: SourceQueryResume | null) => void>();
      const writer = new SourceQueryResumeWriter(write);
      workspace.subscribe(() => writer.save(workspace, 'grid', true));
      expect(
        await restoreSourceQueryWorkspace({
          workspace,
          isCurrent: () => true,
          read: () => saved,
          prepare: async () => true,
          complete: vi.fn<SourceQueryRestoreAttempt['complete']>(),
        }),
      ).toBe(false);
      expect(workspace.getSnapshot()).toMatchObject({ requested: true, opening: false });
      expect(write).not.toHaveBeenCalled();
    },
  );

  it('restores Photo only after native metadata and source watches are ready', async () => {
    const workspace = fixture();
    const complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
    const prepare = vi.fn<SourceQueryRestoreAttempt['prepare']>(async () => true);
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        read: () => saved,
        prepare,
        complete,
      }),
    ).toBe(true);
    expect(prepare).toHaveBeenCalledOnce();
    expect(workspace.getSnapshot().selection.selectedLocationKey).toBe(ITEM);
    expect(complete).toHaveBeenCalledWith('focus');
  });
  it('restores the original grid when a saved temporary Photo view becomes empty', async () => {
    const workspace = fixture(true);
    const complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        prepare: async () => true,
        complete,
        read: () => ({
          ...saved,
          returnView: {
            filter: { ...saved.filter, favoriteOnly: true },
            sort: saved.sort,
            activeItemId: ITEM,
            activeIndex: 0,
            pageOffset: 0,
            windowLimit: 1,
            selectedItemIds: [ITEM],
            selectionAnchorItemId: ITEM,
          },
        }),
      }),
    ).toBe(true);
    expect(workspace.getSnapshot().returnView).toBeNull();
    expect(workspace.getSnapshot().session.view.filter.favoriteOnly).toBe(true);
    expect(complete).toHaveBeenCalledWith('grid');
  });

  it('leaves idle home alone when there is no aggregate signet', async () => {
    const workspace = fixture();
    const prepare = vi.fn<SourceQueryRestoreAttempt['prepare']>(async () => true),
      complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        read: () => null,
        prepare,
        complete,
      }),
    ).toBe(false);
    expect(prepare).not.toHaveBeenCalled();
    expect(complete).not.toHaveBeenCalled();
    expect(workspace.getSnapshot().requested).toBe(false);
  });
  it('does not replace an OS file session admitted during startup preparation', async () => {
    const workspace = fixture();
    const complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
    let current = true;
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => current,
        read: () => saved,
        prepare: async () => {
          current = false;
          return true;
        },
        complete,
      }),
    ).toBe(false);
    expect(complete).not.toHaveBeenCalled();
    expect(workspace.getSnapshot().requested).toBe(false);
  });
  it('does not restore over an aggregate query explicitly opened before startup', async () => {
    const workspace = fixture();
    await workspace.open([ROOT]);
    const prepare = vi.fn<SourceQueryRestoreAttempt['prepare']>(async () => true);
    expect(
      await restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        read: () => saved,
        prepare,
        complete: vi.fn<SourceQueryRestoreAttempt['complete']>(),
      }),
    ).toBe(false);
    expect(prepare).not.toHaveBeenCalled();
  });
  it.each(['open', 'close', 'view'] as const)(
    'does not supersede an explicit %s during startup preparation',
    async (action) => {
      const workspace = fixture();
      const complete = vi.fn<SourceQueryRestoreAttempt['complete']>();
      const prepare = Promise.withResolvers<boolean>();
      const run = restoreSourceQueryWorkspace({
        workspace,
        isCurrent: () => true,
        read: () => saved,
        prepare: () => prepare.promise,
        complete,
      });
      if (action === 'open') await workspace.open([ROOT]);
      else if (action === 'view')
        await workspace.setView({
          ...workspace.getSnapshot().session.view,
          filter: { ...saved.filter, favoriteOnly: true },
        });
      else workspace.close();
      const context = workspace.getSnapshot();
      prepare.resolve(true);
      expect(await run).toBe(false);
      expect(complete).not.toHaveBeenCalled();
      expect(workspace.getSnapshot()).toBe(context);
    },
  );
  it('deduplicates writes and clears explicit context changes while preserving teardown', async () => {
    const workspace = fixture();
    const write = vi.fn<(bookmark: SourceQueryResume | null) => void>();
    const writer = new SourceQueryResumeWriter(write);
    workspace.subscribe(() => writer.save(workspace, 'focus'));
    await workspace.resume(saved);
    expect(write).toHaveBeenLastCalledWith({
      ...saved,
      windowLimit: 1,
      selectedItemIds: [ITEM],
      selectionAnchorItemId: ITEM,
    });
    const calls = write.mock.calls.length;
    writer.save(workspace, 'focus');
    expect(write).toHaveBeenCalledTimes(calls);
    workspace.dispose();
    expect(write).toHaveBeenCalledTimes(calls);
    await workspace.resume(saved);
    workspace.subscribe(() => writer.save(workspace, 'grid'));
    workspace.close();
    expect(write).toHaveBeenLastCalledWith(null);
  });
});
