import {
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
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';

import { browseAssetInFolder, buildBrowseFolderTree } from './browse-folder-model';
import { RECENT_LIBRARIES_REFRESH_EVENT } from './hooks/use-library-switcher';
import {
  browseClassificationFilterIsActive,
  installLibraryServiceE2EAdapter,
} from './services/library-service';
import { EMPTY_PHOTO_INSPECT_INFO, installPhotoServiceE2EAdapter } from './services/photo-service';
import { installRenameServiceE2EAdapter } from './services/rename-service';
import type { AssetSelectionMode } from './stores/library-selection';
import { useLibraryStore } from './stores/use-library-store';

const E2ELibraryPayloadSchema = Schema.Struct({
  rootId: Schema.String,
  rootPath: Schema.String,
  total: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  offset: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
  assets: Schema.Array(BrowseAssetSchema),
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
  readonly selectLocation: (locationKey: string, mode?: AssetSelectionMode) => void;
  readonly selectLocationSet: (locationKeys: ReadonlyArray<string>) => void;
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

  installLibraryServiceE2EAdapter({
    listRecentLibraries: async () =>
      [...recentLibraries.values()].map((library) => ({
        rootId: library.rootId,
        rootPath: library.rootPath,
        total: library.total,
      })),
    openLibrary: async (rootId, limit) => {
      const library = recentLibraries.get(rootId.toLowerCase());
      if (!library) return null;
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

  const e2eHistogramChannel = Array.from({ length: 64 }, (_, index) => (index === 20 ? 40 : 2));
  installPhotoServiceE2EAdapter({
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

  window.infiniteViewerE2E = {
    hydrateLibrary: (payload) => {
      const library = decodeE2ELibraryPayload(payload);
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
      for (const payload of libraries) {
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
    clearSelection: () => useLibraryStore.getState().selectLocation(null),
    getResumeExecuteCount: () => resumeExecuteCount,
    getCatalogAssets: () => sortedCatalogAssets(EMPTY_BROWSE_CLASSIFICATION_FILTER),
    getBrowseAssets: () => [...useLibraryStore.getState().assets],
    selectLocation: (locationKey, mode = 'replace') =>
      useLibraryStore.getState().selectLocation(locationKey, mode),
    selectLocationSet: (locationKeys: ReadonlyArray<string>) =>
      useLibraryStore.getState().selectLocationSet(locationKeys),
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
