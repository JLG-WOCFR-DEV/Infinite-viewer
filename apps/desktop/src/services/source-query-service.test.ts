import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Effect } from 'effect';
import { beforeEach, afterEach, describe, expect, it } from 'vitest';

import {
  browseSourceQuery,
  chooseCatalogSources,
  createSourceQuery,
  listChosenSources,
  readSourceQuery,
  readSourceQueryItems,
  setSourceQueryMembers,
  chooseSourceFolders,
  prepareSourceFolders,
  discardFolderGrant,
  removeChosenSource,
  consumeSourceIntake,
  searchSourceQuery,
  reconcileSourceQuerySelection,
} from './source-query-service';

const QUERY = '00000000-0000-4000-8000-000000000001';
const ROOT = '00000000-0000-4000-8000-000000000002';
const OTHER = '00000000-0000-4000-8000-000000000003';
const query = { queryId: QUERY, revision: 2, sourceIds: [ROOT, OTHER] };
const sources = [ROOT, OTHER].map((rootId, position) => ({
  rootId,
  name: `Source ${position}`,
  position,
  chosenAtMs: 1,
  depth: 'direct',
  available: position === 0,
}));
const request = {
  queryId: QUERY,
  expectedRevision: 2,
  filter: { minimumRating: null, favoriteOnly: false, label: null },
  sort: { field: 'name', direction: 'asc' },
  offset: 10,
  limit: 20,
} as const;
const page = { queryId: QUERY, revision: 2, offset: 10, total: 0, catalogTotal: 5, items: [] };
const selectedItems = [4, 5].map((n) => ({
  itemId: `00000000-0000-4000-8000-00000000000${n}`,
  asset: {
    assetId: ROOT,
    rootId: OTHER,
    locationKey: `00000000-0000-4000-8000-00000000000${n + 2}`,
    layoutIndex: n * 100,
    relativePath: `image${n}.png`,
    fileName: `image${n}.png`,
    mediaType: 'image/png',
    width: 8,
    height: 8,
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
}));
const batch = {
  batchGrantId: QUERY,
  sourceIds: [OTHER, ROOT],
  chosenSources: sources,
  scanGrants: [OTHER, ROOT].map((rootId, index) => ({
    rootId,
    depth: 'direct',
    folderGrantId: `00000000-0000-4000-8000-00000000000${index + 4}`,
  })),
};

beforeEach(() => Object.defineProperty(globalThis, 'window', { configurable: true, value: globalThis }));
afterEach(() => clearMocks());

describe('source query IPC', () => {
  it('validates the revision and exact caller order of off-page selection metadata', async () => {
    const selectionRequest = {
      queryId: QUERY,
      expectedRevision: 2,
      filter: request.filter,
      sort: request.sort,
      itemIds: selectedItems.map((item) => item.itemId),
    };
    const response = { queryId: QUERY, revision: 2, items: selectedItems };
    mockIPC((command, args) => {
      expect(command).toBe('library_read_source_query_items');
      expect(args).toEqual({ payload: selectionRequest });
      return response;
    });
    await expect(Effect.runPromise(readSourceQueryItems(selectionRequest))).resolves.toEqual(response);
    for (const invalid of [
      { ...response, revision: 3 },
      { ...response, queryId: ROOT },
      { ...response, items: selectedItems.toReversed() },
      { ...response, items: selectedItems.slice(0, 1) },
    ]) {
      mockIPC(() => invalid);
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each assertion must finish before replacing the global IPC mock.
      await expect(Effect.runPromise(readSourceQueryItems(selectionRequest))).rejects.toThrow(
        'regroupement ou à sa révision',
      );
    }
    let invoked = false;
    mockIPC(() => {
      invoked = true;
      return response;
    });
    await expect(
      Effect.runPromise(readSourceQueryItems({ ...selectionRequest, itemIds: [] })),
    ).rejects.toThrow(/Expected/u);
    expect(invoked).toBe(false);
  });
  it('removes only the requested opaque source and accepts an idempotent acknowledgement', async () => {
    const calls: unknown[] = [];
    const result = {
      rootId: ROOT,
      removed: true,
      watchStopped: true,
      cancelledScanCount: 1,
      discardedGrantCount: 2,
      chosenSources: sources.slice(1),
    };
    mockIPC((command, args) => {
      calls.push({ command, args });
      return result;
    });
    await expect(Effect.runPromise(removeChosenSource(ROOT))).resolves.toEqual(result);
    expect(calls).toEqual([{ command: 'library_remove_chosen_source', args: { rootId: ROOT } }]);
    mockIPC(() => ({
      ...result,
      removed: false,
      watchStopped: false,
      cancelledScanCount: 0,
      discardedGrantCount: 0,
    }));
    await expect(Effect.runPromise(removeChosenSource(ROOT))).resolves.toMatchObject({ removed: false });
  });

  it('rejects a removal acknowledgement for another source and invalid requests before IPC', async () => {
    mockIPC(() => ({
      rootId: OTHER,
      removed: true,
      watchStopped: false,
      cancelledScanCount: 0,
      discardedGrantCount: 0,
      chosenSources: [],
    }));
    await expect(Effect.runPromise(removeChosenSource(ROOT))).rejects.toThrow(/autre dossier/u);
    const calls: unknown[] = [];
    mockIPC((...args) => {
      calls.push(args);
      return null;
    });
    await expect(Effect.runPromise(removeChosenSource('/private/source'))).rejects.toThrow(/UUID/u);
    expect(calls).toEqual([]);
  });
  it('validates source search context and rejects malformed requests before IPC', async () => {
    const searchRequest = { ...request, query: ' image ', limit: 40 };
    const searchPage = {
      queryId: QUERY,
      revision: 2,
      query: 'image',
      offset: 10,
      total: 20,
      contextTotal: 800,
      catalogTotal: 900,
      items: [],
    };
    mockIPC(() => searchPage);
    await expect(Effect.runPromise(searchSourceQuery(searchRequest))).resolves.toEqual(searchPage);
    mockIPC(() => ({ ...searchPage, revision: 3 }));
    await expect(Effect.runPromise(searchSourceQuery(searchRequest))).rejects.toThrow(/contexte/u);
    const calls: string[] = [];
    mockIPC((command) => {
      calls.push(command);
      return searchPage;
    });
    await expect(Effect.runPromise(searchSourceQuery({ ...searchRequest, limit: 101 }))).rejects.toThrow(
      /Expected/u,
    );
    expect(calls).toEqual([]);
  });

  it('selects an opaque folder batch and accepts picker cancellation', async () => {
    const intake = { batchGrantId: QUERY, viewerOpenRevision: 7 };
    mockIPC(() => intake);
    await expect(Effect.runPromise(chooseSourceFolders())).resolves.toEqual(intake);
    mockIPC(() => null);
    await expect(Effect.runPromise(chooseSourceFolders())).resolves.toBeNull();
    mockIPC(() => ({ ...intake, batchGrantId: '/private/folder' }));
    await expect(Effect.runPromise(chooseSourceFolders())).rejects.toThrow(/UUID/u);
  });

  it('consumes and validates a pending native intake without returning local paths', async () => {
    const notice = { kind: 'folders', intake: { batchGrantId: QUERY, viewerOpenRevision: 8 } };
    const calls: string[] = [];
    mockIPC((command) => {
      calls.push(command);
      return notice;
    });
    await expect(Effect.runPromise(consumeSourceIntake())).resolves.toEqual(notice);
    expect(calls).toEqual(['library_consume_source_intake']);
    mockIPC(() => null);
    await expect(Effect.runPromise(consumeSourceIntake())).resolves.toBeNull();
    mockIPC(() => ({ ...notice, intake: { ...notice.intake, viewerOpenRevision: -1 } }));
    await expect(Effect.runPromise(consumeSourceIntake())).rejects.toThrow(/Expected/u);
  });

  it('prepares ordered scan capabilities and can explicitly discard one', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      return command === 'library_prepare_source_folders' ? batch : true;
    });
    await expect(Effect.runPromise(prepareSourceFolders(QUERY))).resolves.toEqual(batch);
    await expect(Effect.runPromise(discardFolderGrant(batch.scanGrants[0]!.folderGrantId))).resolves.toBe(
      true,
    );
    expect(calls).toEqual([
      { command: 'library_prepare_source_folders', args: { batchGrantId: QUERY } },
      {
        command: 'library_discard_folder_grant',
        args: { folderGrantId: batch.scanGrants[0]!.folderGrantId },
      },
    ]);
  });

  it('validates folder capabilities before IPC and rejects a batch from another selection', async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      return batch;
    });
    await expect(Effect.runPromise(prepareSourceFolders('/folder'))).rejects.toThrow(/UUID/u);
    await expect(Effect.runPromise(discardFolderGrant('invalid'))).rejects.toThrow(/UUID/u);
    expect(calls).toBe(0);
    await expect(
      Effect.runPromise(prepareSourceFolders('00000000-0000-4000-8000-000000000009')),
    ).rejects.toThrow('autre choix');
  });

  it('chooses opaque roots and retains inaccessible source metadata', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      return sources;
    });
    await expect(Effect.runPromise(chooseCatalogSources([ROOT, OTHER]))).resolves.toEqual(sources);
    await expect(Effect.runPromise(listChosenSources())).resolves.toEqual(sources);
    expect(calls).toEqual([
      { command: 'library_choose_catalog_sources', args: { sourceIds: [ROOT, OTHER] } },
      { command: 'library_list_chosen_sources', args: {} },
    ]);
  });

  it('rejects a partially acknowledged choice', async () => {
    mockIPC(() => [sources[0]]);
    await expect(Effect.runPromise(chooseCatalogSources([ROOT, OTHER]))).rejects.toThrow(
      'toutes les sources',
    );
  });

  it('validates membership before invoking native commands', async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      return query;
    });
    await expect(Effect.runPromise(createSourceQuery([ROOT, ROOT]))).rejects.toThrow(/Predicate/u);
    await expect(Effect.runPromise(chooseCatalogSources([]))).rejects.toThrow(/minItems/u);
    expect(calls).toBe(0);
  });

  it('creates an ordered query and reads it using its separate identity', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      return query;
    });
    await expect(Effect.runPromise(createSourceQuery([ROOT, OTHER]))).resolves.toEqual(query);
    await expect(Effect.runPromise(readSourceQuery(QUERY))).resolves.toEqual(query);
    expect(calls).toEqual([
      { command: 'library_create_source_query', args: { sourceIds: [ROOT, OTHER] } },
      { command: 'library_read_source_query', args: { queryId: QUERY } },
    ]);
    mockIPC(() => ({ ...query, sourceIds: [OTHER, ROOT] }));
    await expect(Effect.runPromise(createSourceQuery([ROOT, OTHER]))).rejects.toThrow('sources choisies');
  });

  it.each([
    { ...page, queryId: OTHER },
    { ...page, revision: 1 },
    { ...page, offset: 0 },
  ])('rejects cross-query or stale page response %#', async (invalid) => {
    mockIPC(() => invalid);
    await expect(Effect.runPromise(browseSourceQuery(request))).rejects.toThrow(
      'regroupement ou à sa révision',
    );
  });
  it('rejects a response belonging to another query', async () => {
    mockIPC(() => ({ ...query, queryId: '00000000-0000-4000-8000-000000000006' }));
    await expect(Effect.runPromise(readSourceQuery(QUERY))).rejects.toThrow('autre regroupement');
  });

  it('submits filters, sorting and pagination in one native query request', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_browse_source_query');
      expect(args).toEqual({ payload: request });
      return page;
    });
    await expect(Effect.runPromise(browseSourceQuery(request))).resolves.toEqual(page);
  });

  it('checks membership mutation identity, order and revision', async () => {
    mockIPC((command, args) => {
      expect(command).toBe('library_set_source_query_members');
      expect(args).toEqual({ queryId: QUERY, expectedRevision: 2, sourceIds: [OTHER] });
      return { ...query, revision: 3, sourceIds: [OTHER] };
    });
    await expect(Effect.runPromise(setSourceQueryMembers(QUERY, 2, [OTHER]))).resolves.toEqual({
      ...query,
      revision: 3,
      sourceIds: [OTHER],
    });
    mockIPC(() => ({ ...query, revision: 1, sourceIds: [OTHER] }));
    await expect(Effect.runPromise(setSourceQueryMembers(QUERY, 2, [OTHER]))).rejects.toThrow(
      'regroupement demandé',
    );
  });

  it('preserves native failure without manufacturing a query', async () => {
    mockIPC(() => {
      throw new Error('revision conflict');
    });
    await expect(Effect.runPromise(createSourceQuery([ROOT]))).rejects.toThrow('n’a pas pu aboutir');
  });
});

describe('source selection reconciliation boundary', () => {
  it('requires the exact native revision before accepting complete selection metadata', async () => {
    const payload = {
      queryId: QUERY,
      expectedRevision: 2,
      filter: request.filter,
      sort: request.sort,
      selectedItemIds: [ROOT],
      activeItemId: ROOT,
      selectionAnchorItemId: ROOT,
      fallbackIndex: 0,
    };
    const result = {
      queryId: QUERY,
      revision: 2,
      total: 1,
      selectedItemIds: [ROOT],
      activeItemId: ROOT,
      activeIndex: 0,
      selectionAnchorItemId: ROOT,
    };
    mockIPC((command) => {
      if (command !== 'library_reconcile_source_query_selection') throw new Error('Wrong command');
      return result;
    });
    expect(await Effect.runPromise(reconcileSourceQuerySelection(payload))).toEqual(result);
    mockIPC(() => ({ ...result, revision: 3 }));
    await expect(Effect.runPromise(reconcileSourceQuerySelection(payload))).rejects.toThrow(
      'changé de contexte',
    );
    await expect(
      Effect.runPromise(reconcileSourceQuerySelection({ ...payload, selectedItemIds: [ROOT, ROOT] })),
    ).rejects.toThrow(/Expected/u);
  });
});
