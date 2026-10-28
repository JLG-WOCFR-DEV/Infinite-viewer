import { installApplicationCloseFixture } from './application-close-e2e-adapter';
import {
  LIBRARY_COMMANDS,
  TrashHistoryEntrySchema,
  type TrashHistoryEntry,
  type TrashHistoryAction,
  DEFAULT_BROWSE_SORT,
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  BrowseAssetSchema,
  ScanIssueSchema,
  type BrowseClassificationFilter,
  type BrowseSort,
  type BrowseAsset,
  type CanvasRect,
  type RenameExecutionResult,
  type RenameOperationReport,
  type RenameOperationSummary,
  type RenamePreviewResult,
  type RenameResumeResult,
  type SourceScanDepth,
  type SourceQuery,
  SourceQueryMembershipSchema,
  SourceQueryPageRequestSchema,
  SourceQueryItemsRequestSchema,
  SourceQuerySearchRequestSchema,
  SourceQuerySelectionRequestSchema,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';

import { browseAssetInFolder, buildBrowseFolderTree } from './browse-folder-model';
import { RECENT_LIBRARIES_REFRESH_EVENT } from './hooks/use-library-switcher';
import {
  browseClassificationFilterIsActive,
  installLibraryServiceE2EAdapter,
} from './services/library-service';
import { EMPTY_PHOTO_INSPECT_INFO, installPhotoServiceE2EAdapter } from './services/photo-service';
import { setTrashHistoryE2EAdapter } from './services/trash-history-service';
import { installRenameServiceE2EAdapter } from './services/rename-service';
import {
  installSourceQueryE2EAdapter,
  setSourceFolderSelectionForE2E,
} from './services/source-query-service';
import { installSourceScanE2EAdapter } from './services/source-scan-service';
import type { AssetSelectionMode } from './stores/library-selection';
import { useLibraryStore } from './stores/use-library-store';
import { createSourceQueryRenameE2EAdapter } from './source-query-rename-e2e-adapter';
import { sourceQueryForE2E, sourceQueryReadStateForE2E } from './source-query-e2e-registry';
import {
  armSourceQueryResumeBarrier,
  getSourceQueryResumeBarrier,
  releaseSourceQueryResumeBarrier,
} from './source-query-resume-e2e-barrier';

const E2ELibraryPayloadSchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
  unscannedDescendants: Schema.optional(Schema.Array(BrowseAssetSchema)),
  issues: Schema.optional(Schema.Array(ScanIssueSchema)),
  scanSummary: Schema.optional(
    Schema.NullOr(
      Schema.Struct({
        discoveredCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
        skippedCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
        removedLocationCount: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
        recoveredFromScanId: Schema.NullOr(Schema.String),
      }),
    ),
  ),
});
type E2ELibraryPayload = typeof E2ELibraryPayloadSchema.Type;

export const decodeE2ELibraryPayload = Schema.decodeUnknownSync(E2ELibraryPayloadSchema);
const decodeE2ELibraryPayloads = Schema.decodeUnknownSync(Schema.Array(E2ELibraryPayloadSchema));

interface E2ERenameScenario {
  readonly preview?: RenamePreviewResult;
  readonly execution?: RenameExecutionResult;
  readonly executionDelayMs?: number;
  readonly operations?: ReadonlyArray<RenameOperationSummary>;
  readonly operationsAfterForward?: ReadonlyArray<RenameOperationSummary>;
  readonly report?: RenameOperationReport;
  readonly undo?: {
    readonly preview: RenamePreviewResult;
    readonly execution: RenameExecutionResult;
    readonly executionDelayMs?: number;
  };
  readonly resume?: {
    readonly resumeToken: string;
    readonly result: RenameResumeResult;
    readonly assetsAfterResume?: ReadonlyArray<BrowseAsset>;
    readonly executionDelayMs?: number;
    readonly failFirstExecute?: boolean;
    readonly executeFailureCode?: 'manualAttention' | 'resumeUnavailable' | 'staleResume';
  };
}

interface CanvasNativePositionCommit {
  readonly anchorItemId: string;
  readonly positions: ReadonlyArray<{
    readonly itemId: string;
    readonly rect: CanvasRect;
    readonly previousRect?: CanvasRect | null;
  }>;
}

interface CanvasHistoryE2EHooks {
  readonly undo: () => void;
  readonly redo: () => void;
  readonly applyNativeCommit: (commit: CanvasNativePositionCommit) => void;
}

interface InfiniteViewerE2EBridge {
  readonly setBoardSessionStatus: (status: unknown) => void;
  readonly getBoardSessionRequests: () => unknown[];
  readonly finishBoardSession: (status: unknown, count: number, lostReply?: boolean) => void;
  readonly setBoardGestureAnswer: (count: number | null) => void;
  readonly getBoardGestureRequests: () => unknown;
  readonly getBoardLastRequest: () => unknown;
  readonly requestClose: (target: 'window' | 'application') => void;
  readonly getCloseDecisions: () => Array<{ requestId: string; approved: boolean }>;
  readonly failClose: () => void;
  readonly setBoardDocuments: (documents: unknown, failure?: boolean) => void;
  readonly setBoardCheckpointOutcome: (outcome: 'resume' | 'revision' | null) => void;
  readonly getBoardCheckpointRequests: () => unknown[];
  readonly setBoardNoteOutcome: (outcome: 'revision' | 'lostReply' | null) => void;
  readonly getBoardNotes: (boardId: string) => Array<[string, string]>;
  readonly setTrashHistory: (entries: unknown, failure?: 'read' | 'apply' | null, delayMs?: number) => void;
  readonly getTrashHistoryActions: () => ReadonlyArray<{ operationId: string; action: TrashHistoryAction }>;

  readonly setSourceQueryRenamePreviewDelay: (value: number) => void;
  readonly getSourceQueryRenameCounts: () => { readonly preview: number; readonly execute: number };
  readonly getSourceQueryContext: () => SourceQuery | null;
  readonly getSourceQueryOrderLength: () => number;
  readonly selectAllFixtureQueryItems: () => number;
  readonly getSourceQueryReadState: typeof sourceQueryReadStateForE2E;
  readonly armSourceQueryResumeBarrier: typeof armSourceQueryResumeBarrier;
  readonly getSourceQueryResumeBarrier: typeof getSourceQueryResumeBarrier;
  readonly releaseSourceQueryResumeBarrier: typeof releaseSourceQueryResumeBarrier;
  readonly setSourceFolderSelection: (payloads: unknown) => void;
  readonly setSourceAvailability: (rootId: string, available: boolean) => void;
  readonly setSourceFolderGrantSelection: (grantId: string | null) => void;
  readonly hydrateLibrary: (payload: E2ELibraryPayload) => void;
  readonly installRecentLibraries: (payloads: ReadonlyArray<E2ELibraryPayload>) => void;
  readonly installRenameScenario: (scenario: E2ERenameScenario | null) => void;
  readonly setLibraryReadDelay: (delayMs: number) => void;
  readonly getActiveLibraryReadCount: () => number;
  readonly getSelection: () => {
    readonly selectedLocationKey: string | null;
    readonly selectedLocationKeys: ReadonlyArray<string>;
  };
  readonly navigateBrowseWindow: (offset: number, limit: number) => void;
  readonly clearSelection: () => void;
  readonly getCatalogAssets: () => ReadonlyArray<BrowseAsset>;
  readonly getBrowseAssets: () => ReadonlyArray<BrowseAsset>;
  readonly getResumeExecuteCount: () => number;
  readonly getPhotoFileActions: () => ReadonlyArray<{
    readonly action: string;
    readonly assetId: string;
    readonly locationKey: string;
  }>;
  readonly failPhotoFileActions: (fail: boolean) => void;
  readonly selectLocation: (locationKey: string, mode?: AssetSelectionMode) => void;
  readonly selectLocationSet: (locationKeys: ReadonlyArray<string>) => void;
  readonly navigateSourceQueryTo: (index: number) => Promise<void>;
  readonly registerCanvasHistory: (hooks: CanvasHistoryE2EHooks | null) => void;
  readonly applyCanvasNativeCommit: (commit: CanvasNativePositionCommit) => void;
  readonly undoCanvas: () => void;
  readonly redoCanvas: () => void;
  readonly getLibraryCanvasRects: () => Record<string, CanvasRect | null>;
}

const E2E_RENAME_CURSOR_PREFIX = 'ivr1_';

function encodeRenameCursor(offset: number): string {
  return `${E2E_RENAME_CURSOR_PREFIX}${offset.toString(16).padStart(80, '0')}`;
}

function decodeRenameCursor(cursor: string | undefined): number {
  if (!cursor) return 0;
  if (!cursor.startsWith(E2E_RENAME_CURSOR_PREFIX)) throw new Error('Unexpected rename cursor.');
  return Number.parseInt(cursor.slice(-8), 16);
}

function unfinished(entry: TrashHistoryEntry): boolean {
  return ['prepared', 'moved', 'restoring'].includes(entry.state);
}

function sameUuid(left: string, right: string): boolean {
  return left.toLowerCase() === right.toLowerCase();
}

function compareCatalogAssets(left: BrowseAsset, right: BrowseAsset, sort: BrowseSort): number {
  const direction = sort.direction === 'asc' ? 1 : -1;
  let comparison = 0;
  if (sort.field === 'rating') comparison = left.rating - right.rating;
  else if (left.relativePath !== right.relativePath) {
    comparison = left.relativePath < right.relativePath ? -1 : 1;
  }
  if (comparison !== 0) return comparison * direction;
  return left.locationKey.localeCompare(right.locationKey);
}

declare global {
  interface Window {
    infiniteViewerE2E?: InfiniteViewerE2EBridge;
  }
}

export function installE2EBridge(): void {
  const {
    setSessionStatus: setBoardSessionStatus,
    getSessionRequests: getBoardSessionRequests,
    finishSession: finishBoardSession,
    setDocuments: setBoardDocuments,
    setCheckpointOutcome: setBoardCheckpointOutcome,
    readCheckpointRequests: getBoardCheckpointRequests,
    readRequest: getBoardLastRequest,
    setGestureAnswer: setBoardGestureAnswer,
    readGestureRequests: getBoardGestureRequests,
    setNoteOutcome: setBoardNoteOutcome,
    readNotes: getBoardNotes,
  } = installBoardDocumentFixture();
  let catalogRootId: string | null = null;
  let catalogAssets: ReadonlyArray<BrowseAsset> = [];
  let catalogTotal = 0;
  const recentLibraries = new Map<string, E2ELibraryPayload>();
  const manualCollections = new Map<
    string,
    { readonly collectionId: string; readonly name: string; readonly assetIds: Set<string> }
  >();
  let renameOperations: ReadonlyArray<RenameOperationSummary> = [];
  let libraryReadDelayMs = 0;
  let activeLibraryReadCount = 0;
  let resumeExecuteCount = 0;
  let canvasHistoryHooks: CanvasHistoryE2EHooks | null = null;
  const waitForLibraryRead = async () => {
    activeLibraryReadCount += 1;
    try {
      if (libraryReadDelayMs > 0) {
        await new Promise((resolve) => window.setTimeout(resolve, libraryReadDelayMs));
      }
    } finally {
      activeLibraryReadCount -= 1;
    }
  };
  const sortedCatalogAssets = (
    filter: BrowseClassificationFilter,
    sort: BrowseSort = DEFAULT_BROWSE_SORT,
    folderPrefix: string | null = null,
  ) => {
    const filteredAssets: Array<BrowseAsset> = [];
    const sortedAssets = catalogAssets.toSorted((left, right) => compareCatalogAssets(left, right, sort));
    for (const asset of sortedAssets) {
      if (
        (filter.minimumRating === null || asset.rating >= filter.minimumRating) &&
        (!filter.favoriteOnly || asset.favorite) &&
        (filter.label === null || asset.label === filter.label) &&
        browseAssetInFolder(asset.relativePath, folderPrefix)
      ) {
        filteredAssets.push({ ...asset, layoutIndex: filteredAssets.length });
      }
    }
    return filteredAssets;
  };

  const sourceScanDepths = new Map<string, SourceScanDepth>();
  const sourceScanGrants = new Map<string, string>();
  const scanSyntheticFolder = async (
    folderGrantId: string,
    scanId: string,
    onProgress: (progress: import('@infinite-viewer/contracts').ScanProgress) => void,
  ) => {
    const rootId = sourceScanGrants.get(folderGrantId);
    sourceScanGrants.delete(folderGrantId);
    if (!rootId) throw new Error('Synthetic scan grant is unavailable.');
    const library = recentLibraries.get(rootId.toLowerCase());
    if (!library) throw new Error('Synthetic source is unavailable.');
    const indexed = rootId === catalogRootId ? [...catalogAssets] : [...library.assets];
    const descendants =
      sourceScanDepths.get(rootId.toLowerCase()) === 'recursive' ? (library.unscannedDescendants ?? []) : [];
    const known = new Set(indexed.map((asset) => asset.locationKey));
    for (const asset of descendants)
      if (!known.has(asset.locationKey)) {
        known.add(asset.locationKey);
        indexed.push({ ...asset });
      }
    const total = indexed.length;
    const discoveredCount =
      sourceScanDepths.get(rootId.toLowerCase()) === 'recursive'
        ? total
        : indexed.filter((asset) => !/[\\/]/.test(asset.relativePath)).length;
    onProgress({
      scanId,
      rootId,
      discoveredCount,
      skippedCount: 0,
      issueCount: 0,
      processedCount: discoveredCount,
      totalCount: discoveredCount,
      committedCount: discoveredCount,
      recoveredFromScanId: null,
      completed: true,
    });
    recentLibraries.set(rootId.toLowerCase(), { ...library, total, assets: indexed });
    for (const query of sourceQueries.values())
      if (query.header.sourceIds.includes(rootId))
        query.header = { ...query.header, revision: query.header.revision + 1 };
    if (rootId === catalogRootId) {
      catalogAssets = indexed;
      catalogTotal = total;
    }
    return {
      scanId,
      rootId,
      rootPath: library.rootPath,
      discoveredCount,
      skippedCount: 0,
      issueCount: 0,
      removedLocationCount: 0,
      recoveredFromScanId: null,
      issues: [],
    };
  };
  const chosenSourceIds = new Map<string, number>();
  const sourceQueries = new Map<
    string,
    { header: SourceQuery; locations: Map<string, string>; paths: Map<string, string> }
  >();
  const sourceQueryRows = (queryId: string, filter: BrowseClassificationFilter, sort: BrowseSort) => {
    const query = sourceQueries.get(queryId);
    if (!query) throw new Error('Synthetic query is unavailable.');
    const unique = new Map<string, BrowseAsset>();
    for (const rootId of query.header.sourceIds) {
      const library = recentLibraries.get(rootId.toLowerCase());
      if (!library) continue;
      const assets = rootId === catalogRootId ? catalogAssets : library.assets;
      for (const asset of assets) {
        if (sourceScanDepths.get(rootId.toLowerCase()) !== 'recursive' && /[\\/]/u.test(asset.relativePath))
          continue;
        const key = `${library.rootPath}/${asset.relativePath}`.replaceAll('\\', '/');
        if (!unique.has(key)) unique.set(key, { ...asset, rootId });
      }
    }
    const sorted = [...unique.entries()]
      .filter(
        ([, asset]) =>
          !asset.missing &&
          (filter.minimumRating === null || asset.rating >= filter.minimumRating) &&
          (!filter.favoriteOnly || asset.favorite) &&
          (filter.label === null || asset.label === filter.label),
      )
      .toSorted(([, left], [, right]) => {
        const value =
          sort.field === 'rating'
            ? left.rating - right.rating
            : left.fileName.localeCompare(right.fileName, 'en', { numeric: true, sensitivity: 'base' });
        return value * (sort.direction === 'asc' ? 1 : -1);
      });
    return {
      catalogTotal: unique.size,
      items: sorted.map(([key, asset], layoutIndex) => {
        const itemId = query.locations.get(asset.locationKey) ?? query.paths.get(key) ?? crypto.randomUUID();
        query.locations.set(asset.locationKey, itemId);
        query.paths.set(key, itemId);
        return { itemId, asset: { ...asset, layoutIndex, canvasRect: null } };
      }),
    };
  };
  let nextSourcePosition = 0;
  const sourceAvailability = new Map<string, boolean>();
  let folderSelection: ReadonlyArray<E2ELibraryPayload> | null = null;
  const folderBatches = new Map<string, ReadonlyArray<E2ELibraryPayload>>();
  const chooseSyntheticRoot = (rootId: string) => {
    if (Schema.is(Schema.UUID)(rootId) && !chosenSourceIds.has(rootId.toLowerCase()))
      chosenSourceIds.set(rootId.toLowerCase(), nextSourcePosition++);
  };
  const chosenSources = () =>
    [...chosenSourceIds].map(([id, position]) => {
      const library = recentLibraries.get(id);
      return {
        rootId: library?.rootId ?? id,
        name: (library?.rootPath.split(/[\\/]/).findLast(Boolean) ?? 'Dossier').slice(0, 80),
        position,
        chosenAtMs: 1,
        depth: sourceScanDepths.get(id) ?? 'direct',
        available: library !== undefined && (sourceAvailability.get(id) ?? true),
      };
    });
  const queryRenameAdapter = createSourceQueryRenameE2EAdapter({
    query: (queryId) => sourceQueries.get(queryId)?.header,
    rows: (queryId, filter, sort) => sourceQueryRows(queryId, filter, sort).items,
    applyNames: (preview) => {
      const names = new Map(preview.entries.map((entry) => [entry.locationKey, entry.targetName]));
      const change = (asset: BrowseAsset): BrowseAsset => {
        const name = names.get(asset.locationKey);
        return name
          ? { ...asset, fileName: name, relativePath: asset.relativePath.replace(/[^/\\]+$/u, name) }
          : asset;
      };
      for (const [id, library] of recentLibraries)
        recentLibraries.set(id, { ...library, assets: library.assets.map(change) });
      catalogAssets = catalogAssets.map(change);
      const query = sourceQueries.get(preview.queryId);
      if (query) query.header = { ...query.header, revision: query.header.revision + 1 };
    },
  });
  installSourceQueryE2EAdapter({
    invoke: async (command, args) => {
      if (command.startsWith('rename_source_query_'))
        return queryRenameAdapter.invoke(command, args['payload']);
      if (command === LIBRARY_COMMANDS.createSourceQuery) {
        const sourceIds = Schema.decodeUnknownSync(SourceQueryMembershipSchema)(args['sourceIds']);
        const header = { queryId: crypto.randomUUID(), revision: 1, sourceIds };
        sourceQueries.set(header.queryId, { header, locations: new Map(), paths: new Map() });
        return header;
      }
      if (command === LIBRARY_COMMANDS.reconcileSourceQuerySelection) {
        const request = Schema.decodeUnknownSync(SourceQuerySelectionRequestSchema)(args['payload']);
        const query = sourceQueries.get(request.queryId);
        if (!query || query.header.revision !== request.expectedRevision)
          throw new Error('Synthetic selection revision changed.');
        const { items } = sourceQueryRows(request.queryId, request.filter, request.sort);
        const order = new Map(items.map((item, index) => [item.itemId, index]));
        const selected = request.selectedItemIds.filter((id) => order.has(id));
        let active =
          request.activeItemId && selected.includes(request.activeItemId)
            ? request.activeItemId
            : (selected[0] ?? null);
        if (!active && request.selectedItemIds.length && items.length) {
          active = items[Math.min(request.fallbackIndex ?? 0, items.length - 1)]!.itemId;
          selected.push(active);
        }
        return {
          queryId: request.queryId,
          revision: request.expectedRevision,
          total: items.length,
          selectedItemIds: selected,
          activeItemId: active,
          activeIndex: active ? order.get(active)! : null,
          selectionAnchorItemId:
            request.selectionAnchorItemId && order.has(request.selectionAnchorItemId)
              ? request.selectionAnchorItemId
              : active,
        };
      }
      if (command === LIBRARY_COMMANDS.searchSourceQuery) {
        const request = Schema.decodeUnknownSync(SourceQuerySearchRequestSchema)(args['payload']);
        const query = sourceQueries.get(request.queryId);
        if (!query || query.header.revision !== request.expectedRevision)
          throw new Error('Synthetic query revision changed.');
        const context = sourceQueryRows(request.queryId, request.filter, request.sort);
        const terms =
          request.query
            .normalize('NFD')
            .replace(/\p{Mark}/gu, '')
            .toLowerCase()
            .match(/[\p{Letter}\p{Number}]+/gu) ?? [];
        const hits = context.items.filter(({ asset }) => {
          const words =
            `${asset.fileName} ${asset.relativePath}`
              .normalize('NFD')
              .replace(/\p{Mark}/gu, '')
              .toLowerCase()
              .match(/[\p{Letter}\p{Number}]+/gu) ?? [];
          return terms.length > 0 && terms.every((term) => words.some((word) => word.startsWith(term)));
        });
        return {
          queryId: request.queryId,
          revision: query.header.revision,
          query: request.query.trim(),
          offset: request.offset,
          total: hits.length,
          contextTotal: context.items.length,
          catalogTotal: context.catalogTotal,
          items: hits.slice(request.offset, request.offset + request.limit),
        };
      }
      if (command === LIBRARY_COMMANDS.readSourceQuery) {
        const query = sourceQueries.get(String(args['queryId']));
        if (!query) throw new Error('Synthetic query is unavailable.');
        return query.header;
      }
      if (command === LIBRARY_COMMANDS.setSourceQueryMembers) {
        const query = sourceQueries.get(String(args['queryId']));
        if (!query || query.header.revision !== args['expectedRevision'])
          throw new Error('Synthetic query revision changed.');
        query.header = {
          ...query.header,
          revision: query.header.revision + 1,
          sourceIds: Schema.decodeUnknownSync(SourceQueryMembershipSchema)(args['sourceIds']),
        };
        return query.header;
      }
      if (
        command === LIBRARY_COMMANDS.browseSourceQuery ||
        command === LIBRARY_COMMANDS.readSourceQueryItems
      ) {
        const request =
          command === LIBRARY_COMMANDS.browseSourceQuery
            ? Schema.decodeUnknownSync(SourceQueryPageRequestSchema)(args['payload'])
            : Schema.decodeUnknownSync(SourceQueryItemsRequestSchema)(args['payload']);
        const query = sourceQueries.get(request.queryId);
        if (!query || query.header.revision !== request.expectedRevision)
          throw new Error('Synthetic query revision changed.');
        const result = sourceQueryRows(request.queryId, request.filter, request.sort);
        if ('itemIds' in request) {
          const items = new Map(result.items.map((item) => [item.itemId, item]));
          return {
            queryId: request.queryId,
            revision: query.header.revision,
            items: request.itemIds.map((itemId) => {
              const item = items.get(itemId);
              if (!item) throw new Error('Synthetic display item is unavailable.');
              return item;
            }),
          };
        }
        return {
          queryId: request.queryId,
          revision: query.header.revision,
          offset: request.offset,
          total: result.items.length,
          catalogTotal: result.catalogTotal,
          items: result.items.slice(request.offset, request.offset + request.limit),
        };
      }
      if (command === LIBRARY_COMMANDS.listChosenSources) return chosenSources();
      if (command === LIBRARY_COMMANDS.chooseFolders) {
        const selection = folderSelection;
        folderSelection = null;
        if (!selection?.length) return null;
        const id = crypto.randomUUID();
        folderBatches.set(id, selection);
        return { batchGrantId: id, viewerOpenRevision: 0 };
      }
      if (command === LIBRARY_COMMANDS.prepareSourceFolders) {
        const id = String(args['batchGrantId']);
        const selection = folderBatches.get(id);
        folderBatches.delete(id);
        if (!selection) throw new Error('Synthetic selection expired.');
        if (
          new Set([...chosenSourceIds.keys(), ...selection.map((root) => root.rootId.toLowerCase())]).size >
          24
        )
          throw new Error('Source limit reached.');
        const scanGrants = selection.map((library) => {
          recentLibraries.set(library.rootId.toLowerCase(), library);
          chooseSyntheticRoot(library.rootId);
          const folderGrantId = crypto.randomUUID();
          sourceScanGrants.set(folderGrantId, library.rootId);
          return {
            rootId: library.rootId,
            depth: sourceScanDepths.get(library.rootId.toLowerCase()) ?? 'direct',
            folderGrantId,
          };
        });
        return {
          batchGrantId: id,
          sourceIds: selection.map((library) => library.rootId),
          chosenSources: chosenSources(),
          scanGrants,
        };
      }
      if (command === LIBRARY_COMMANDS.discardFolderGrant) {
        const id = String(args['folderGrantId']);
        return sourceScanGrants.delete(id) || folderBatches.delete(id);
      }
      if (command === LIBRARY_COMMANDS.removeChosenSource) {
        const rootId = String(args['rootId']);
        const removed = chosenSourceIds.delete(rootId.toLowerCase());
        if (removed)
          for (const query of sourceQueries.values()) {
            if (query.header.sourceIds.includes(rootId))
              query.header = {
                ...query.header,
                revision: query.header.revision + 1,
                sourceIds: query.header.sourceIds.filter((id) => id !== rootId),
              };
          }
        let discardedGrantCount = 0;
        for (const [id, root] of sourceScanGrants)
          if (root.toLowerCase() === rootId.toLowerCase()) {
            sourceScanGrants.delete(id);
            discardedGrantCount += 1;
          }
        return {
          rootId,
          removed,
          watchStopped: removed,
          cancelledScanCount: 0,
          discardedGrantCount,
          chosenSources: chosenSources(),
        };
      }
      throw new Error('Unsupported synthetic source command.');
    },
  });
  installSourceScanE2EAdapter({
    scan: async (request, onProgress) => ({
      generationId: crypto.randomUUID(),
      result: await scanSyntheticFolder(request.folderGrantId, request.scanId, onProgress),
    }),
    read: async (rootId) => ({ rootId, depth: sourceScanDepths.get(rootId.toLowerCase()) ?? 'direct' }),
    update: async (rootId, depth) => {
      if (!recentLibraries.has(rootId.toLowerCase())) throw new Error('Synthetic source is unavailable.');
      sourceScanDepths.set(rootId.toLowerCase(), depth);
      const folderGrantId = crypto.randomUUID();
      sourceScanGrants.set(folderGrantId, rootId);
      return { rootId, depth, folderGrantId };
    },
  });
  installLibraryServiceE2EAdapter({
    scanFolder: scanSyntheticFolder,
    listRecentLibraries: async () =>
      [...recentLibraries.values()].map((library) => ({
        rootId: library.rootId,
        rootPath: library.rootPath,
        total: library.total,
      })),
    openLibrary: async (rootId, limit) => {
      const library = recentLibraries.get(rootId.toLowerCase());
      if (!library) return null;
      chooseSyntheticRoot(library.rootId);
      catalogRootId = library.rootId;
      catalogTotal = library.total;
      catalogAssets = library.assets.map((asset) => ({ ...asset }));
      return {
        rootId: library.rootId,
        rootPath: library.rootPath,
        offset: library.offset,
        total: library.total,
        assets: library.assets.slice(0, limit).map((asset) => ({ ...asset })),
      };
    },
    browsePage: async (rootId, offset, limit, filter, collectionId, sort, folderPrefix = null) => {
      await waitForLibraryRead();
      const scopedAssets = rootId === catalogRootId ? sortedCatalogAssets(filter, sort, folderPrefix) : [];
      const collection = collectionId ? manualCollections.get(collectionId.toLowerCase()) : null;
      const assets = collection
        ? scopedAssets.reduce<Array<BrowseAsset>>((matches, asset) => {
            if (collection.assetIds.has(asset.assetId.toLowerCase())) {
              matches.push({ ...asset, layoutIndex: matches.length });
            }
            return matches;
          }, [])
        : scopedAssets;
      const total =
        collectionId || browseClassificationFilterIsActive(filter) || folderPrefix
          ? assets.length
          : catalogTotal;
      return { rootId, offset, total, assets: assets.slice(offset, offset + limit) };
    },
    listBrowseFolders: async (rootId, collectionId) => {
      const scopedAssets =
        rootId === catalogRootId ? sortedCatalogAssets(EMPTY_BROWSE_CLASSIFICATION_FILTER) : [];
      const collection = collectionId ? manualCollections.get(collectionId.toLowerCase()) : null;
      const assets = collection
        ? scopedAssets.filter((asset) => collection.assetIds.has(asset.assetId.toLowerCase()))
        : scopedAssets;
      return buildBrowseFolderTree(assets.map((asset) => asset.relativePath));
    },
    browseLocations: async (rootId, locationKeys) => {
      await waitForLibraryRead();
      const requested = new Set(locationKeys);
      const assets = rootId === catalogRootId ? sortedCatalogAssets(EMPTY_BROWSE_CLASSIFICATION_FILTER) : [];
      return {
        rootId,
        total: catalogTotal,
        assets: assets.filter((asset) => requested.has(asset.locationKey)),
      };
    },
    updateClassifications: async (payload) => {
      const updates = new Map(payload.assets.map((asset) => [asset.assetId, asset]));
      catalogAssets = catalogAssets.map((asset) => {
        const update = updates.get(asset.assetId);
        return update
          ? {
              ...asset,
              rating: update.rating,
              favorite: update.favorite,
              label: update.label,
            }
          : asset;
      });
      for (const [rootId, library] of recentLibraries) {
        const apply = (assets: ReadonlyArray<BrowseAsset>) =>
          assets.map((asset) => {
            const update = updates.get(asset.assetId);
            return update
              ? { ...asset, rating: update.rating, favorite: update.favorite, label: update.label }
              : asset;
          });
        recentLibraries.set(rootId, {
          ...library,
          assets: apply(library.assets),
          ...(library.unscannedDescendants
            ? { unscannedDescendants: apply(library.unscannedDescendants) }
            : {}),
        });
      }
      for (const query of sourceQueries.values())
        query.header = { ...query.header, revision: query.header.revision + 1 };
      return payload;
    },
    listCollections: async (rootId) =>
      [...manualCollections.values()].map((collection) => ({
        collectionId: collection.collectionId,
        name: collection.name,
        assetCount:
          rootId === catalogRootId
            ? catalogAssets.filter((asset) => collection.assetIds.has(asset.assetId.toLowerCase())).length
            : 0,
      })),
    createCollection: async (name) => {
      const normalized = name.trim();
      const characters = Array.from(normalized);
      if (
        !normalized ||
        characters.length > 80 ||
        characters.some((character) => /\p{Cc}/u.test(character))
      ) {
        throw new Error('Nom de collection invalide.');
      }
      const collectionId = crypto.randomUUID();
      manualCollections.set(collectionId.toLowerCase(), {
        collectionId,
        name: normalized,
        assetIds: new Set(),
      });
      return { collectionId, name: normalized, assetCount: 0 };
    },
    deleteCollection: async (collectionId) => manualCollections.delete(collectionId.toLowerCase()),
    mutateCollection: async (rootId, collectionId, locationKeys, add) => {
      const collection = manualCollections.get(collectionId.toLowerCase());
      if (!collection || rootId !== catalogRootId) throw new Error('Collection indisponible.');
      const requested = new Set(locationKeys);
      const assets = catalogAssets.filter((asset) => requested.has(asset.locationKey));
      if (assets.length !== requested.size) throw new Error('Emplacement indisponible.');
      let changedCount = 0;
      for (const asset of assets) {
        const assetId = asset.assetId.toLowerCase();
        if (add) {
          if (!collection.assetIds.has(assetId)) {
            collection.assetIds.add(assetId);
            changedCount += 1;
          }
        } else if (collection.assetIds.delete(assetId)) {
          changedCount += 1;
        }
      }
      return { collectionId: collection.collectionId, changedCount };
    },
  });

  const photoFileActions: Array<{ action: string; assetId: string; locationKey: string }> = [];
  let failPhotoFileActions = false;
  const e2eHistogramChannel = Array.from({ length: 64 }, (_, index) => (index === 20 ? 40 : 2));
  const syntheticTrash: string[] = [];
  const setPhysicalFileMissing = (key: string, missing: boolean) => {
    const roots = new Set<string>();
    for (const [id, library] of recentLibraries) {
      const assets = (id === catalogRootId ? catalogAssets : library.assets).map((asset) => {
        if (`${library.rootPath}/${asset.relativePath}`.replaceAll('\\', '/') !== key) return asset;
        roots.add(library.rootId);
        return { ...asset, missing };
      });
      recentLibraries.set(id, { ...library, assets });
      if (id === catalogRootId) catalogAssets = assets;
    }
    for (const query of sourceQueries.values()) {
      if (query.header.sourceIds.some((id) => roots.has(id)))
        query.header = { ...query.header, revision: query.header.revision + 1 };
    }
  };
  installPhotoServiceE2EAdapter({
    moveToTrash: async (payload) => {
      if (failPhotoFileActions) throw new Error('Synthetic file action failure');
      for (const [id, library] of recentLibraries) {
        const asset = (id === catalogRootId ? catalogAssets : library.assets).find(
          (row) => row.locationKey === payload.locationKey && row.assetId === payload.assetId && !row.missing,
        );
        if (!asset) continue;
        const key = `${library.rootPath}/${asset.relativePath}`.replaceAll('\\', '/');
        setPhysicalFileMissing(key, true);
        syntheticTrash.push(key);
        photoFileActions.push({ action: 'moveToTrash', ...payload });
        return { trashed: true, canUndo: true };
      }
      throw new Error('Synthetic file location is unavailable');
    },
    undoTrash: async () => {
      if (failPhotoFileActions) throw new Error('Synthetic file action failure');
      const key = syntheticTrash.pop();
      if (!key) return { restored: false };
      setPhysicalFileMissing(key, false);
      return { restored: true };
    },
    fileAction: async (action, payload) => {
      if (failPhotoFileActions) throw new Error('Synthetic clipboard failure');
      photoFileActions.push({ action, ...payload });
    },
    inspectSelection: async () => ({
      ...EMPTY_PHOTO_INSPECT_INFO,
      fileSizeBytes: 2048,
      histogram: {
        luma: e2eHistogramChannel,
        red: e2eHistogramChannel,
        green: e2eHistogramChannel,
        blue: e2eHistogramChannel,
      },
    }),
  });

  let trashEntries: ReadonlyArray<TrashHistoryEntry> = [];
  let trashFailure: 'read' | 'apply' | null = null;
  let trashDelay = 0;
  const trashActions: Array<{ operationId: string; action: TrashHistoryAction }> = [];
  setTrashHistoryE2EAdapter({
    read: async (cursor) => {
      if (trashFailure === 'read') throw new Error('Owned history fixture read refused');
      const index = cursor === null ? 0 : trashEntries.findIndex((entry) => entry.operationId === cursor) + 1;
      const entries = trashEntries.slice(index, index + 20);
      return {
        supported: true,
        entries,
        nextCursor: index + 20 < trashEntries.length ? (entries.at(-1)?.operationId ?? null) : null,
        total: trashEntries.length,
        pending: trashEntries.filter(unfinished).length,
        active: trashEntries.filter((entry) => unfinished(entry) || entry.state === 'trashed').length,
        capacity: 1024,
        terminalCapacity: 256,
      };
    },
    apply: async (operationId, action) => {
      trashActions.push({ operationId, action });
      if (trashDelay) await new Promise((resolve) => window.setTimeout(resolve, trashDelay));
      if (trashFailure === 'apply') return { applied: false, restored: false };
      const entry = trashEntries.find((row) => row.operationId === operationId);
      if (!entry) return { applied: false, restored: false };
      if (action === 'forget') trashEntries = trashEntries.filter((row) => row.operationId !== operationId);
      else
        trashEntries = trashEntries.map((row) =>
          row.operationId !== operationId
            ? row
            : {
                ...row,
                state:
                  action === 'restore' || row.state === 'restoring'
                    ? 'restored'
                    : row.state === 'prepared'
                      ? 'cancelled'
                      : 'trashed',
                failureCode: null,
              },
        );
      return { applied: true, restored: action === 'restore' || entry.state === 'restoring' };
    },
  });
  window.infiniteViewerE2E = {
    setBoardSessionStatus,
    getBoardSessionRequests,
    finishBoardSession,
    ...installApplicationCloseFixture(),
    setBoardDocuments,
    setBoardCheckpointOutcome,
    getBoardCheckpointRequests,
    setBoardNoteOutcome,
    getBoardNotes,
    setBoardGestureAnswer,
    getBoardGestureRequests,
    getBoardLastRequest,
    setTrashHistory: (entries, failure = null, delayMs = 0) => {
      trashEntries = Schema.decodeUnknownSync(Schema.Array(TrashHistoryEntrySchema))(entries);
      trashFailure = failure;
      trashDelay = Math.max(0, Math.min(delayMs, 2000));
      trashActions.length = 0;
      window.dispatchEvent(new Event('focus'));
    },
    getTrashHistoryActions: () => [...trashActions],
    setSourceQueryRenamePreviewDelay: queryRenameAdapter.setPreviewDelay,
    getSourceQueryRenameCounts: queryRenameAdapter.counts,
    setSourceFolderGrantSelection: setSourceFolderSelectionForE2E,
    setSourceFolderSelection: (payloads) => {
      folderSelection = decodeE2ELibraryPayloads(payloads);
    },
    setSourceAvailability: (rootId, available) => {
      const id = Schema.decodeUnknownSync(Schema.UUID)(rootId).toLowerCase();
      if (!chosenSourceIds.has(id)) throw new Error('Unknown chosen fixture source');
      sourceAvailability.set(id, Schema.decodeUnknownSync(Schema.Boolean)(available));
    },
    getPhotoFileActions: () => [...photoFileActions],
    failPhotoFileActions: (fail) => {
      failPhotoFileActions = fail;
    },
    hydrateLibrary: (payload) => {
      const library = decodeE2ELibraryPayload(payload);
      chooseSyntheticRoot(library.rootId);
      catalogRootId = library.rootId;
      catalogTotal = library.total;
      catalogAssets = library.assets.map((asset) => ({ ...asset }));
      recentLibraries.set(library.rootId.toLowerCase(), {
        ...library,
        assets: library.assets.map((asset) => ({ ...asset })),
      });
      useLibraryStore.getState().setLibrary({
        rootId: library.rootId,
        rootPath: library.rootPath,
        total: library.total,
        offset: library.offset,
        assets: library.assets,
        issues: library.issues ?? [],
        ...(library.scanSummary === undefined ? {} : { scanSummary: library.scanSummary }),
      });
    },
    installRecentLibraries: (payloads) => {
      const libraries = decodeE2ELibraryPayloads(payloads);
      recentLibraries.clear();
      chosenSourceIds.clear();
      sourceAvailability.clear();
      for (const payload of libraries) {
        chooseSyntheticRoot(payload.rootId);
        recentLibraries.set(payload.rootId.toLowerCase(), {
          ...payload,
          assets: payload.assets.map((asset) => ({ ...asset })),
        });
      }
      window.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
    },
    installRenameScenario: (scenario) => {
      renameOperations = scenario?.operations ?? [];
      resumeExecuteCount = 0;
      installRenameServiceE2EAdapter(
        scenario
          ? {
              preview: async () => {
                if (!scenario.preview)
                  throw new Error('No forward preview is installed for this E2E scenario.');
                return scenario.preview;
              },
              undoPreview: async (payload) => {
                if (!scenario.undo) throw new Error('No Undo preview is installed for this E2E scenario.');
                const expectedOperationId =
                  scenario.operationsAfterForward?.find((operation) => operation.availableAction === 'undo')
                    ?.operationId ??
                  scenario.operations?.find((operation) => operation.availableAction === 'undo')
                    ?.operationId ??
                  scenario.execution?.operationId;
                if (
                  !catalogRootId ||
                  !sameUuid(payload.rootId, catalogRootId) ||
                  !expectedOperationId ||
                  !sameUuid(payload.completedOperationId, expectedOperationId)
                ) {
                  throw new Error('Undo preview payload does not match the installed root and operation.');
                }
                return scenario.undo.preview;
              },
              listOperations: async ({ rootId, limit = 25, cursor }) => {
                const offset = decodeRenameCursor(cursor);
                const operations = renameOperations.filter((operation) => sameUuid(operation.rootId, rootId));
                const end = Math.min(offset + limit, operations.length);
                return {
                  operations: operations.slice(offset, end),
                  nextCursor: end < operations.length ? encodeRenameCursor(end) : null,
                };
              },
              operationReport: async ({ rootId, operationId }) => {
                const report = scenario.report;
                return report && sameUuid(report.rootId, rootId) && sameUuid(report.operationId, operationId)
                  ? report
                  : null;
              },
              resumePrepare: async (payload) => {
                const operation = renameOperations.find(
                  (candidate) => candidate.availableAction === 'resume',
                );
                if (
                  !scenario.resume ||
                  !operation ||
                  !sameUuid(payload.rootId, operation.rootId) ||
                  !sameUuid(payload.operationId, operation.operationId) ||
                  payload.revision !== operation.revision
                ) {
                  throw new Error('Resume prepare payload does not match the installed operation.');
                }
                return { resumeToken: scenario.resume.resumeToken };
              },
              resumeExecute: async (payload) => {
                const operation = renameOperations.find(
                  (candidate) => candidate.availableAction === 'resume',
                );
                if (
                  !scenario.resume ||
                  !operation ||
                  !sameUuid(payload.rootId, operation.rootId) ||
                  !sameUuid(payload.operationId, operation.operationId) ||
                  payload.revision !== operation.revision ||
                  !sameUuid(payload.resumeToken, scenario.resume.resumeToken)
                ) {
                  throw new Error('Resume execute payload does not match the prepared capability.');
                }
                resumeExecuteCount += 1;
                if (scenario.resume.failFirstExecute && resumeExecuteCount === 1) {
                  throw { code: 'indeterminate', message: 'Synthetic lost Resume response.' };
                }
                if (scenario.resume.executeFailureCode) {
                  throw {
                    code: scenario.resume.executeFailureCode,
                    message: 'Synthetic invalidated Resume capability.',
                  };
                }
                if (scenario.resume.executionDelayMs && scenario.resume.executionDelayMs > 0) {
                  await new Promise((resolve) =>
                    window.setTimeout(resolve, scenario.resume?.executionDelayMs),
                  );
                }
                if (scenario.resume.assetsAfterResume) {
                  catalogAssets = scenario.resume.assetsAfterResume.map((asset) => ({ ...asset }));
                }
                renameOperations = [
                  {
                    ...operation,
                    state: scenario.resume.result.state,
                    revision: scenario.resume.result.revision,
                    availableAction:
                      scenario.resume.result.state === 'needsAttention'
                        ? 'reviewRoot'
                        : scenario.resume.result.state === 'completed' && operation.kind === 'forward'
                          ? 'undo'
                          : null,
                  },
                ];
                return scenario.resume.result;
              },
              execute: async (preview) => {
                const executionScenario =
                  scenario.preview &&
                  scenario.execution &&
                  sameUuid(preview.previewId, scenario.preview.previewId)
                    ? { result: scenario.execution, delayMs: scenario.executionDelayMs }
                    : scenario.undo && sameUuid(preview.previewId, scenario.undo.preview.previewId)
                      ? { result: scenario.undo.execution, delayMs: scenario.undo.executionDelayMs }
                      : null;
                if (!executionScenario) {
                  throw new Error(`No execution is installed for preview ${preview.previewId}.`);
                }
                if (executionScenario.delayMs && executionScenario.delayMs > 0) {
                  await new Promise((resolve) => window.setTimeout(resolve, executionScenario.delayMs));
                }
                const targets = new Map(
                  preview.entries.map((entry) => [entry.locationKey, entry.targetName]),
                );
                catalogAssets = catalogAssets.map((asset) => {
                  const targetName = targets.get(asset.locationKey);
                  if (!targetName) return asset;
                  const separatorIndex = Math.max(
                    asset.relativePath.lastIndexOf('/'),
                    asset.relativePath.lastIndexOf('\\'),
                  );
                  const prefix = separatorIndex < 0 ? '' : asset.relativePath.slice(0, separatorIndex + 1);
                  return { ...asset, relativePath: `${prefix}${targetName}`, fileName: targetName };
                });
                if (scenario.undo && sameUuid(preview.previewId, scenario.undo.preview.previewId)) {
                  const parentOperationId =
                    renameOperations.find((operation) => operation.availableAction === 'undo')?.operationId ??
                    scenario.execution?.operationId;
                  if (!catalogRootId || !parentOperationId) {
                    throw new Error('Undo terminal history lacks its root or parent operation.');
                  }
                  renameOperations = [
                    {
                      operationId: scenario.undo.execution.operationId,
                      rootId: catalogRootId,
                      kind: 'undo',
                      parentOperationId,
                      state: 'completed',
                      entryCount: scenario.undo.preview.entryCount,
                      revision: '1',
                      createdAtMs: '3000',
                      updatedAtMs: '4000',
                      availableAction: null,
                    },
                    ...renameOperations.map((operation) =>
                      operation.availableAction === 'undo'
                        ? { ...operation, availableAction: null }
                        : operation,
                    ),
                  ];
                } else {
                  renameOperations = scenario.operationsAfterForward ?? renameOperations;
                }
                return executionScenario.result;
              },
            }
          : null,
      );
    },
    setLibraryReadDelay: (delayMs) => {
      libraryReadDelayMs = Math.max(0, delayMs);
    },
    getActiveLibraryReadCount: () => activeLibraryReadCount,
    getSelection: () => {
      const query = sourceQueryForE2E();
      if (query) return query.getSnapshot().selection;
      const state = useLibraryStore.getState();
      return {
        selectedLocationKey: state.selectedLocationKey,
        selectedLocationKeys: [...state.selectedLocationKeys],
      };
    },
    navigateBrowseWindow: (offset, limit) => {
      if (!catalogRootId) throw new Error('No E2E catalogue root is installed.');
      const state = useLibraryStore.getState();
      const assets = sortedCatalogAssets(EMPTY_BROWSE_CLASSIFICATION_FILTER);
      state.setBrowseWindow(
        {
          rootId: catalogRootId,
          offset,
          total: assets.length,
          assets: assets.slice(offset, offset + limit),
        },
        state.catalogRevision,
      );
    },
    clearSelection: () => {
      const query = sourceQueryForE2E();
      if (query) query.select(null);
      else useLibraryStore.getState().selectLocation(null);
    },
    getResumeExecuteCount: () => resumeExecuteCount,
    getCatalogAssets: () => sortedCatalogAssets(EMPTY_BROWSE_CLASSIFICATION_FILTER),
    getBrowseAssets: () => [
      ...(sourceQueryForE2E()?.getSnapshot().assets ?? useLibraryStore.getState().assets),
    ],
    getSourceQueryContext: () => sourceQueryForE2E()?.getSnapshot().session.query ?? null,
    getSourceQueryOrderLength: () => sourceQueryForE2E()?.getSnapshot().orderedItemIds.length ?? 0,
    selectAllFixtureQueryItems: () => {
      // Browser fixtures have no native renderer to supply the complete layout order.
      // Resolve synthetic display IDs without hydrating off-page assets into application state.
      const workspace = sourceQueryForE2E();
      const context = workspace?.getSnapshot().context;
      if (!workspace || !context) throw new Error('Missing accepted query fixture context');
      const { items } = sourceQueryRows(context.queryId, context.filter, context.sort);
      workspace.selectSet(items.map((item) => item.itemId));
      return items.length;
    },
    getSourceQueryReadState: sourceQueryReadStateForE2E,
    armSourceQueryResumeBarrier,
    getSourceQueryResumeBarrier,
    releaseSourceQueryResumeBarrier,
    navigateSourceQueryTo: async (index) => {
      const query = sourceQueryForE2E();
      if (!query) throw new Error('No source query is active');
      await query.navigateTo(index);
    },
    selectLocation: (locationKey, mode = 'replace') => {
      const query = sourceQueryForE2E();
      if (query) query.select(locationKey, mode);
      else useLibraryStore.getState().selectLocation(locationKey, mode);
    },
    selectLocationSet: (locationKeys: ReadonlyArray<string>) => {
      const query = sourceQueryForE2E();
      if (query) query.selectSet(locationKeys);
      else useLibraryStore.getState().selectLocationSet(locationKeys);
    },
    registerCanvasHistory: (hooks) => {
      canvasHistoryHooks = hooks;
    },
    applyCanvasNativeCommit: (commit) => {
      canvasHistoryHooks?.applyNativeCommit(commit);
    },
    undoCanvas: () => {
      canvasHistoryHooks?.undo();
    },
    redoCanvas: () => {
      canvasHistoryHooks?.redo();
    },
    getLibraryCanvasRects: () =>
      Object.fromEntries(
        useLibraryStore.getState().assets.map((asset) => [asset.locationKey, asset.canvasRect]),
      ),
  };
}
import { installBoardDocumentFixture } from './board-document-e2e-adapter';
