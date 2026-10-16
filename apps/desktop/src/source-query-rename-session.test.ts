import type {
  SourceQueryPage,
  SourceQueryPageRequest,
  SourceQuerySelection,
  BrowseAsset,
  SourceQueryRenamePreviewRequest,
} from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';
import { SourceQueryRenamePreviewRequestSchema } from '@infinite-viewer/contracts';
import { Effect, Schema } from 'effect';
import { SourceQueryWorkspace, type SourceQueryWorkspacePorts } from './source-query-workspace';
import { createSourceQueryRenameSession } from './source-query-rename-session';
import { createSourceQueryRenameMutator } from './services/source-query-rename-mutation-service';
import { createSourceQueryRenameReader } from './services/source-query-rename-service';
import { runRenamePanelEffect } from './components/rename-panel-driver';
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

function renamePorts(all: ReturnType<typeof fixture>['all']) {
  let captured: SourceQueryRenamePreviewRequest | undefined;
  const invoke = vi.fn<(command: string, payload: unknown) => Promise<unknown>>(async (command, payload) => {
    if (command.endsWith('_preview')) {
      captured = Schema.decodeUnknownSync(SourceQueryRenamePreviewRequestSchema)(payload);
      const rows = new Map(all.map((row) => [row.itemId, row.asset]));
      return {
        queryId: QUERY,
        expectedRevision: captured.expectedRevision,
        operationId: id(80001),
        previewToken: id(80002),
        planHash: 'a'.repeat(64),
        analysisHash: 'b'.repeat(64),
        entryCount: captured.itemIds.length,
        entries: captured.itemIds.map((itemId, index) => {
          const rowAsset = rows.get(itemId)!;
          return {
            rootId: rowAsset.rootId,
            assetId: rowAsset.assetId,
            locationKey: rowAsset.locationKey,
            sourceName: rowAsset.fileName,
            targetName: `after-${index}.png`,
          };
        }),
      };
    }
    return {
      queryId: QUERY,
      operationId: id(80001),
      state: 'completed',
      revision: '2',
      entryCount: captured!.itemIds.length,
    };
  });
  return {
    invoke,
    ports: {
      mutator: createSourceQueryRenameMutator(invoke),
      reader: createSourceQueryRenameReader(async () => null),
      readQuery: () => Effect.succeed({ queryId: QUERY, revision: 1, sourceIds: [ROOT_A, ROOT_B] }),
      refreshHistory: vi.fn<() => Promise<void>>(async () => {}),
      invalidateResume: vi.fn<() => Promise<void>>(async () => {}),
      focus: () => false,
    },
  };
}

describe('frozen aggregate rename sessions', () => {
  it('previews all 5001 identities in captured order with only 512 resident assets', async () => {
    const { workspace, all } = fixture(5001);
    await workspace.open([ROOT_A, ROOT_B]);
    const itemIds = all.map((row) => row.itemId).toReversed();
    workspace.selectSet(itemIds);
    const { ports, invoke } = renamePorts(all);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    expect(workspace.getSnapshot().assets).toHaveLength(512);
    const frozen = [...workspace.getSnapshot().selection.selectedLocationKeys];
    expect(session.itemIds).toEqual(frozen);
    const preview = await runRenamePanelEffect(session.driver.preview('after-{seq:00}.{ext}'));
    expect(preview.entryCount).toBe(5001);
    expect(invoke.mock.calls[0]?.[1]).toMatchObject({
      queryId: QUERY,
      expectedRevision: '1',
      itemIds: frozen,
    });
    expect(preview.entries[0]?.locationKey).toBe(
      all.find((row) => row.itemId === frozen[0])?.asset.locationKey,
    );
  });

  it('rejects a delayed preview after selection A to B to A and never executes it', async () => {
    const { workspace, all } = fixture(2);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(all[0]!.itemId);
    const { ports, invoke } = renamePorts(all);
    const gate = deferred<unknown>();
    const response = await invoke('rename_source_query_preview', {
      ...workspace.getSnapshot().session.view,
      template: 'after.png',
      queryId: QUERY,
      expectedRevision: '1',
      itemIds: [all[0]!.itemId],
    });
    invoke.mockClear();
    invoke.mockImplementationOnce(async () => gate.promise);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    const pending = runRenamePanelEffect(session.driver.preview('after.png'));
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    workspace.select(all[1]!.itemId);
    workspace.select(all[0]!.itemId);
    gate.resolve(response);
    await expect(pending).rejects.toMatchObject({ code: 'stalePreview' });
    expect(session.driver.isCurrent()).toBe(false);
    expect(ports.refreshHistory).not.toHaveBeenCalled();
  });

  it('retains the fence through identical native echoes and its own catalogue refresh', async () => {
    const { workspace, all } = fixture(2);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(all[0]!.itemId);
    const { ports } = renamePorts(all);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    const preview = await runRenamePanelEffect(session.driver.preview('after.png'));
    workspace.select(all[0]!.itemId);
    expect(session.driver.isCurrent()).toBe(true);
    const receipt = await runRenamePanelEffect(preview.execute);
    await receipt.refresh();
    expect(session.driver.isCurrent()).toBe(true);
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toEqual([all[0]!.itemId]);
    expect(ports.refreshHistory).toHaveBeenCalledTimes(1);
  });

  it('rejects confirmation after a view A to B to A without sending a mutation', async () => {
    const { workspace, all } = fixture(2);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(all[0]!.itemId);
    const { ports, invoke } = renamePorts(all);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    const preview = await runRenamePanelEffect(session.driver.preview('after.png'));
    const original = workspace.getSnapshot().session.view;
    await workspace.setView({ ...original, sort: { ...original.sort, direction: 'desc' } });
    await workspace.setView(original);
    await expect(runRenamePanelEffect(preview.execute)).rejects.toMatchObject({ code: 'stalePreview' });
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('does not refresh a replacement scope after a delayed execution response', async () => {
    const { workspace, all } = fixture(2);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.select(all[0]!.itemId);
    const { ports, invoke } = renamePorts(all);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    const preview = await runRenamePanelEffect(session.driver.preview('after.png'));
    const gate = deferred<unknown>();
    invoke.mockImplementationOnce(async () => gate.promise);
    const pending = runRenamePanelEffect(preview.execute);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    workspace.close();
    await workspace.open([ROOT_A, ROOT_B]);
    gate.resolve({
      queryId: QUERY,
      operationId: id(80001),
      state: 'completed',
      revision: '2',
      entryCount: 1,
    });
    await expect(pending).rejects.toMatchObject({ code: 'stalePreview' });
    expect(ports.refreshHistory).not.toHaveBeenCalled();
  });

  it('keeps an over-limit selection intact and explains the limit before I/O', async () => {
    const { workspace, all } = fixture(10001);
    await workspace.open([ROOT_A, ROOT_B]);
    workspace.selectSet(all.map((row) => row.itemId));
    const { ports, invoke } = renamePorts(all);
    const session = createSourceQueryRenameSession(workspace, ports)!;
    expect(session.itemIds).toHaveLength(10001);
    await expect(runRenamePanelEffect(session.driver.preview('after.png'))).rejects.toMatchObject({
      code: 'invalidRequest',
      message: expect.stringContaining('10 000'),
    });
    expect(invoke).not.toHaveBeenCalled();
    expect(workspace.getSnapshot().selection.selectedLocationKeys).toHaveLength(10001);
  });
});
