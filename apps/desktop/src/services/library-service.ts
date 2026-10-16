import type {
  AssetClassification,
  AssetClassificationBatch,
  AssetCrop,
  AssetGeometry,
  AssetGeometryUpdate,
  AssetNote,
  AssetRotation,
  AssetRotationBatch,
  BrowseAsset,
  BrowseClassificationFilter,
  BrowseFolder,
  BrowseLocationsPage,
  BrowsePage,
  BrowseSort,
  CanvasPositionBatchUpdate,
  CanvasPositionUpdate,
  CollectionMembershipMutation,
  ManualCollectionSummary,
  NormalizedCrop,
  RecentLibrarySummary,
  ReopenedLibrary,
  ScanFolderResult,
  ScanProgress,
  SearchBrowsePage,
} from '@infinite-viewer/contracts';
import {
  LIBRARY_COMMANDS,
  AssetNoteSchema,
  CollectionMembershipMutationSchema,
  DEFAULT_BROWSE_SORT,
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  browseSortIsDefault,
  BrowseLocationsPageSchema,
  BrowseFoldersSchema,
  BrowsePageSchema,
  ManualCollectionSummariesSchema,
  ManualCollectionSummarySchema,
  RecentLibrarySummariesSchema,
  ReopenedLibrarySchema,
  ScanFolderResultSchema,
  ScanProgressSchema,
  SearchBrowsePageSchema,
} from '@infinite-viewer/contracts';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';

import { isE2EMode } from '../e2e-mode';

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

interface LibraryServiceE2EAdapter {
  readonly scanFolder?: (
    folderGrantId: string,
    scanId: string,
    onProgress: (progress: unknown) => void,
  ) => Promise<unknown>;
  readonly listRecentLibraries: () => Promise<unknown>;
  readonly openLibrary: (rootId: string, limit: number) => Promise<unknown>;
  readonly browsePage: (
    rootId: string,
    offset: number,
    limit: number,
    filter: BrowseClassificationFilter,
    collectionId: string | null,
    sort: BrowseSort,
    folderPrefix?: string | null,
  ) => Promise<unknown>;
  readonly listBrowseFolders: (rootId: string, collectionId: string | null) => Promise<unknown>;
  readonly browseLocations: (rootId: string, locationKeys: ReadonlyArray<string>) => Promise<unknown>;
  readonly updateClassifications: (payload: AssetClassificationBatch) => Promise<AssetClassificationBatch>;
  readonly listCollections: (rootId: string) => Promise<unknown>;
  readonly createCollection: (name: string) => Promise<unknown>;
  readonly deleteCollection: (collectionId: string) => Promise<boolean>;
  readonly mutateCollection: (
    rootId: string,
    collectionId: string,
    locationKeys: ReadonlyArray<string>,
    add: boolean,
  ) => Promise<unknown>;
}

let e2eAdapter: LibraryServiceE2EAdapter | null = null;

export function installLibraryServiceE2EAdapter(adapter: LibraryServiceE2EAdapter | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  ) {
    throw new Error('The library test adapter is only available in an E2E build.');
  }
  e2eAdapter = adapter;
}

export async function chooseLibraryFolder(): Promise<string | null> {
  if (!hasTauriRuntime()) {
    return null;
  }

  return invoke<string | null>(LIBRARY_COMMANDS.chooseFolder);
}

export async function openSampleLibrary(): Promise<string | null> {
  if (!hasTauriRuntime()) {
    return null;
  }

  return invoke<string>(LIBRARY_COMMANDS.openSampleLibrary);
}

const decodeReopenedLibrary = Schema.decodeUnknownPromise(Schema.NullOr(ReopenedLibrarySchema));
const decodeRecentLibraries = Schema.decodeUnknownPromise(RecentLibrarySummariesSchema);

export async function openLastLibrary(limit = 512): Promise<ReopenedLibrary | null> {
  if (!hasTauriRuntime()) {
    return null;
  }

  return decodeReopenedLibrary(await invoke<unknown>(LIBRARY_COMMANDS.openLastLibrary, { limit }));
}

export async function listRecentLibraries(limit = 12): Promise<ReadonlyArray<RecentLibrarySummary>> {
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(LIBRARY_COMMANDS.listRecentLibraries, { limit })
    : e2eAdapter
      ? await e2eAdapter.listRecentLibraries()
      : [];
  return decodeRecentLibraries(payload);
}

export async function openLibrary(rootId: string, limit = 512): Promise<ReopenedLibrary | null> {
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(LIBRARY_COMMANDS.openLibrary, { rootId, limit })
    : e2eAdapter
      ? await e2eAdapter.openLibrary(rootId, limit)
      : null;
  const library = await decodeReopenedLibrary(payload);
  if (library && library.rootId.toLowerCase() !== rootId.toLowerCase()) {
    throw new Error('La bibliothèque ouverte ne correspond pas à la racine demandée.');
  }
  return library;
}

const decodeScanFolderResult = Schema.decodeUnknown(ScanFolderResultSchema);
const decodeScanProgress = Schema.decodeUnknownSync(ScanProgressSchema);

function assertScanProgressTransition(previous: ScanProgress | null, current: ScanProgress): void {
  if (
    current.processedCount > current.totalCount ||
    current.committedCount > current.discoveredCount ||
    (current.completed &&
      (current.processedCount !== current.totalCount || current.committedCount !== current.discoveredCount))
  ) {
    throw new RangeError('Native scan progress counters are inconsistent.');
  }
  if (!previous) return;
  if (
    previous.completed ||
    current.scanId !== previous.scanId ||
    current.rootId !== previous.rootId ||
    current.recoveredFromScanId !== previous.recoveredFromScanId ||
    current.totalCount !== previous.totalCount ||
    current.skippedCount !== previous.skippedCount ||
    current.processedCount < previous.processedCount ||
    current.discoveredCount < previous.discoveredCount ||
    current.issueCount < previous.issueCount ||
    current.committedCount < previous.committedCount
  ) {
    throw new RangeError('Native scan progress is not monotone.');
  }
}

export function scanLibraryFolder(folderGrantId: string, onProgress: (progress: ScanProgress) => void) {
  return Effect.suspend(() => {
    const nativeRuntime = hasTauriRuntime();
    const adapter = e2eAdapter;
    if (!nativeRuntime && !adapter?.scanFolder) {
      return Effect.fail(new Error('Le scan de dossiers nécessite l’application Tauri.'));
    }
    const scanId = globalThis.crypto.randomUUID();
    let lastProgress: ScanProgress | null = null;
    let progressFailure: Error | null = null;
    let acceptProgress = true;
    const receiveProgress = (payload: unknown) => {
      if (progressFailure || !acceptProgress) return;
      try {
        const progress = decodeScanProgress(payload);
        assertScanProgressTransition(lastProgress, progress);
        lastProgress = progress;
        onProgress(progress);
      } catch (error: unknown) {
        progressFailure = error instanceof Error ? error : new Error(String(error));
      }
    };
    const progressChannel = nativeRuntime ? new Channel<unknown>(receiveProgress) : null;
    const nativeScan = Effect.async<unknown, Error>((resume) => {
      let settled = false;
      const request = progressChannel
        ? invoke<unknown>(LIBRARY_COMMANDS.scanFolder, {
            folderGrantId,
            scanId,
            onProgress: progressChannel,
          })
        : adapter?.scanFolder
          ? adapter.scanFolder(folderGrantId, scanId, receiveProgress)
          : Promise.reject(new Error('The scan adapter is unavailable.'));
      void request.then(
        (result) => {
          if (!acceptProgress) return;
          settled = true;
          resume(Effect.succeed(result));
        },
        (cause: unknown) => {
          if (!acceptProgress) return;
          settled = true;
          resume(Effect.fail(new Error('L’indexation du dossier a échoué.', { cause })));
        },
      );
      return Effect.promise(async () => {
        acceptProgress = false;
        if (settled) return;
        if (!nativeRuntime) return;
        try {
          await invoke(LIBRARY_COMMANDS.cancelScan, { scanId });
          const idle = await invoke<boolean>(LIBRARY_COMMANDS.waitScanIdle, { scanId });
          if (!idle) {
            console.warn(
              'Le scan a abandonné sa lease, mais une opération fichier native reste bloquée en arrière-plan.',
            );
          }
        } catch (cause: unknown) {
          console.error('L’annulation native de l’indexation a échoué.', cause);
        }
      });
    });
    return nativeScan.pipe(
      Effect.flatMap(decodeScanFolderResult),
      Effect.flatMap((result) => {
        if (progressFailure) return Effect.fail(progressFailure);
        if (
          !lastProgress?.completed ||
          lastProgress.scanId !== scanId ||
          result.scanId !== scanId ||
          lastProgress.rootId !== result.rootId ||
          lastProgress.recoveredFromScanId !== result.recoveredFromScanId ||
          lastProgress.discoveredCount !== result.discoveredCount ||
          lastProgress.skippedCount !== result.skippedCount ||
          lastProgress.issueCount !== result.issueCount
        ) {
          return Effect.fail(
            new Error('Le résultat final de l’indexation ne correspond pas à sa progression.'),
          );
        }
        return Effect.succeed<ScanFolderResult>(result);
      }),
    );
  });
}

export async function readBrowsePage(
  rootId: string,
  offset = 0,
  limit = 2_000,
  filter: BrowseClassificationFilter = EMPTY_BROWSE_CLASSIFICATION_FILTER,
  collectionId: string | null = null,
  sort: BrowseSort = DEFAULT_BROWSE_SORT,
  folderPrefix: string | null = null,
): Promise<BrowsePage> {
  if (hasTauriRuntime()) {
    const command = collectionId
      ? LIBRARY_COMMANDS.browseCollectionPage
      : browseClassificationFilterIsActive(filter) || !browseSortIsDefault(sort) || folderPrefix !== null
        ? LIBRARY_COMMANDS.browseFilteredPage
        : LIBRARY_COMMANDS.browsePage;
    return invoke<BrowsePage>(command, {
      rootId,
      offset,
      limit,
      ...(command === LIBRARY_COMMANDS.browseFilteredPage || command === LIBRARY_COMMANDS.browseCollectionPage
        ? { filter, sort, ...(folderPrefix ? { folderPrefix } : {}) }
        : {}),
      ...(collectionId ? { collectionId } : {}),
    });
  }
  if (e2eAdapter) {
    return Schema.decodeUnknownPromise(BrowsePageSchema)(
      await e2eAdapter.browsePage(rootId, offset, limit, filter, collectionId, sort, folderPrefix),
    );
  }
  return { rootId, offset, total: 0, assets: [] };
}

const decodeBrowseFolders = Schema.decodeUnknownPromise(BrowseFoldersSchema);

export async function listBrowseFolders(
  rootId: string,
  collectionId: string | null = null,
): Promise<ReadonlyArray<BrowseFolder>> {
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(LIBRARY_COMMANDS.listBrowseFolders, { rootId, collectionId })
    : e2eAdapter
      ? await e2eAdapter.listBrowseFolders(rootId, collectionId)
      : [];
  return decodeBrowseFolders(payload);
}

const decodeCollections = Schema.decodeUnknownPromise(ManualCollectionSummariesSchema);
const decodeCollection = Schema.decodeUnknownPromise(ManualCollectionSummarySchema);
const decodeCollectionMutation = Schema.decodeUnknownPromise(CollectionMembershipMutationSchema);

export async function listManualCollections(rootId: string): Promise<ReadonlyArray<ManualCollectionSummary>> {
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(LIBRARY_COMMANDS.listCollections, { rootId })
    : e2eAdapter
      ? await e2eAdapter.listCollections(rootId)
      : [];
  return decodeCollections(payload);
}

export async function createManualCollection(name: string): Promise<ManualCollectionSummary> {
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(LIBRARY_COMMANDS.createCollection, { name })
    : e2eAdapter
      ? await e2eAdapter.createCollection(name)
      : { collectionId: crypto.randomUUID(), name: name.trim(), assetCount: 0 };
  return decodeCollection(payload);
}

export async function deleteManualCollection(collectionId: string): Promise<boolean> {
  return hasTauriRuntime()
    ? invoke<boolean>(LIBRARY_COMMANDS.deleteCollection, { collectionId })
    : e2eAdapter
      ? e2eAdapter.deleteCollection(collectionId)
      : true;
}

async function mutateManualCollection(
  rootId: string,
  collectionId: string,
  locationKeys: ReadonlyArray<string>,
  add: boolean,
): Promise<CollectionMembershipMutation> {
  if (locationKeys.length > 10_000) {
    throw new RangeError('Une collection accepte au maximum 10 000 emplacements par opération.');
  }
  const payload = hasTauriRuntime()
    ? await invoke<unknown>(add ? LIBRARY_COMMANDS.addToCollection : LIBRARY_COMMANDS.removeFromCollection, {
        rootId,
        collectionId,
        locationKeys: [...locationKeys],
      })
    : e2eAdapter
      ? await e2eAdapter.mutateCollection(rootId, collectionId, locationKeys, add)
      : { collectionId, changedCount: 0 };
  const mutation = await decodeCollectionMutation(payload);
  if (mutation.collectionId.toLowerCase() !== collectionId.toLowerCase()) {
    throw new Error('La mutation ne correspond pas à la collection demandée.');
  }
  return mutation;
}

export function addLocationsToManualCollection(
  rootId: string,
  collectionId: string,
  locationKeys: ReadonlyArray<string>,
): Promise<CollectionMembershipMutation> {
  return mutateManualCollection(rootId, collectionId, locationKeys, true);
}

export function removeLocationsFromManualCollection(
  rootId: string,
  collectionId: string,
  locationKeys: ReadonlyArray<string>,
): Promise<CollectionMembershipMutation> {
  return mutateManualCollection(rootId, collectionId, locationKeys, false);
}

export function browseClassificationFilterIsActive(filter: BrowseClassificationFilter): boolean {
  return filter.minimumRating !== null || filter.favoriteOnly || filter.label !== null;
}

const decodeBrowseLocationsPage = Schema.decodeUnknown(BrowseLocationsPageSchema);

export function readBrowseLocations(rootId: string, locationKeys: ReadonlyArray<string>) {
  if (locationKeys.length > 10_000) {
    return Effect.fail(new Error('Le rafraîchissement est limité à 10 000 emplacements.'));
  }
  const adapter = e2eAdapter;
  const load = hasTauriRuntime()
    ? Effect.tryPromise({
        try: () =>
          invoke<unknown>(LIBRARY_COMMANDS.browseLocations, {
            rootId,
            locationKeys: [...locationKeys],
          }),
        catch: (cause) => new Error('Les fichiers renommés ne peuvent pas être relus.', { cause }),
      })
    : adapter
      ? Effect.tryPromise({
          try: () => adapter.browseLocations(rootId, locationKeys),
          catch: (cause) => new Error('Les fichiers renommés ne peuvent pas être relus.', { cause }),
        })
      : Effect.succeed<unknown>({ rootId, total: 0, assets: [] });
  return load.pipe(
    Effect.flatMap(decodeBrowseLocationsPage),
    Effect.flatMap((page) => {
      const requested = new Set(locationKeys);
      const returned = new Set(page.assets.map((asset) => asset.locationKey));
      if (
        page.rootId !== rootId ||
        returned.size !== requested.size ||
        [...requested].some((locationKey) => !returned.has(locationKey))
      ) {
        return Effect.fail(new Error('Le catalogue ne contient plus exactement les fichiers renommés.'));
      }
      return Effect.succeed<BrowseLocationsPage>(page);
    }),
  );
}

const decodeSearchBrowsePage = Schema.decodeUnknown(SearchBrowsePageSchema);
const decodeAssetNote = Schema.decodeUnknown(AssetNoteSchema);

export interface LibrarySearchScopeFields {
  readonly filter?: BrowseClassificationFilter;
  readonly sort?: BrowseSort;
  readonly collectionId?: string | null;
  readonly folderPrefix?: string | null;
}

/** Omits `scope` unless a field differs from the historical whole-library name order. */
export function librarySearchInvokeArguments(
  rootId: string,
  query: string,
  offset: number,
  limit: number,
  scope?: LibrarySearchScopeFields,
): {
  readonly rootId: string;
  readonly query: string;
  readonly offset: number;
  readonly limit: number;
  readonly scope?: {
    readonly filter?: BrowseClassificationFilter;
    readonly sort?: BrowseSort;
    readonly collectionId?: string;
    readonly folderPrefix?: string;
  };
} {
  const activeScope = {
    ...(scope?.filter && browseClassificationFilterIsActive(scope.filter) ? { filter: scope.filter } : {}),
    ...(scope?.sort && !browseSortIsDefault(scope.sort) ? { sort: scope.sort } : {}),
    ...(scope?.collectionId ? { collectionId: scope.collectionId } : {}),
    ...(scope?.folderPrefix ? { folderPrefix: scope.folderPrefix } : {}),
  };
  return {
    rootId,
    query,
    offset,
    limit,
    ...(Object.keys(activeScope).length > 0 ? { scope: activeScope } : {}),
  };
}

export function searchLibraryAssets(
  rootId: string,
  query: string,
  offset = 0,
  limit = 40,
  scope?: LibrarySearchScopeFields,
) {
  const load = hasTauriRuntime()
    ? Effect.tryPromise({
        try: () =>
          invoke<unknown>(
            LIBRARY_COMMANDS.searchAssets,
            librarySearchInvokeArguments(rootId, query, offset, limit, scope),
          ),
        catch: (cause) => new Error('La recherche dans la bibliothèque a échoué.', { cause }),
      })
    : Effect.succeed<unknown>({
        rootId,
        query: query.trim(),
        offset,
        total: 0,
        contextTotal: 0,
        assets: [],
      });

  return load.pipe(
    Effect.flatMap(decodeSearchBrowsePage),
    Effect.map((page): SearchBrowsePage => page),
  );
}

export async function updateAssetClassification(payload: AssetClassification): Promise<AssetClassification> {
  if (!hasTauriRuntime()) {
    return payload;
  }
  return invoke<AssetClassification>(LIBRARY_COMMANDS.updateClassification, { payload });
}

export async function updateAssetClassifications(
  payload: AssetClassificationBatch,
): Promise<AssetClassificationBatch> {
  if (!hasTauriRuntime()) {
    return e2eAdapter ? e2eAdapter.updateClassifications(payload) : payload;
  }
  return invoke<AssetClassificationBatch>(LIBRARY_COMMANDS.updateClassifications, { payload });
}

export function setAssetNote(payload: AssetNote) {
  const load = hasTauriRuntime()
    ? Effect.tryPromise({
        try: () => invoke<unknown>(LIBRARY_COMMANDS.setAssetNote, { payload }),
        catch: (cause) => new Error('La note n’a pas pu être enregistrée.', { cause }),
      })
    : Effect.succeed<unknown>(payload);

  return load.pipe(
    Effect.flatMap(decodeAssetNote),
    Effect.map((note): AssetNote => note),
  );
}

export function readAssetNote(assetId: string) {
  const load = hasTauriRuntime()
    ? Effect.tryPromise({
        try: () => invoke<unknown>(LIBRARY_COMMANDS.readAssetNote, { assetId }),
        catch: (cause) => new Error('La note n’a pas pu être lue.', { cause }),
      })
    : Effect.succeed<unknown>({ assetId, note: null });

  return load.pipe(
    Effect.flatMap(decodeAssetNote),
    Effect.map((note): AssetNote => note),
  );
}

export async function rotateLibraryAsset(
  payload: AssetRotation,
  currentQuarterTurns: number,
  currentGeometryRevision: number,
  currentCrop: NormalizedCrop | null,
  currentStraightenDegrees: number,
): Promise<AssetGeometry> {
  if (!hasTauriRuntime()) {
    const delta = payload.direction === 'clockwise' ? 1 : 3;
    return {
      assetId: payload.assetId,
      quarterTurns: (currentQuarterTurns + delta) % 4,
      straightenDegrees: currentStraightenDegrees,
      geometryRevision: currentGeometryRevision + 1,
      crop: rotateNormalizedCrop(currentCrop, payload.direction),
    };
  }
  return invoke<AssetGeometry>(LIBRARY_COMMANDS.rotateAsset, { payload });
}

export async function rotateLibraryAssets(
  payload: AssetRotationBatch,
  currentAssets: ReadonlyArray<BrowseAsset>,
): Promise<ReadonlyArray<AssetGeometry>> {
  if (!hasTauriRuntime()) {
    const assetsById = new Map(currentAssets.map((asset) => [asset.assetId, asset]));
    return payload.assetIds.map((assetId) => {
      const asset = assetsById.get(assetId);
      if (!asset) {
        throw new Error(`L’asset ${assetId} n’est pas chargé dans la fenêtre courante.`);
      }
      const delta = payload.direction === 'clockwise' ? 1 : 3;
      return {
        assetId,
        quarterTurns: (asset.quarterTurns + delta) % 4,
        straightenDegrees: asset.straightenDegrees,
        geometryRevision: asset.geometryRevision + 1,
        crop: rotateNormalizedCrop(asset.crop, payload.direction),
      };
    });
  }
  return invoke<ReadonlyArray<AssetGeometry>>(LIBRARY_COMMANDS.rotateAssets, { payload });
}

export async function setLibraryAssetCrop(
  payload: AssetCrop,
  currentAsset: BrowseAsset,
): Promise<AssetGeometry> {
  if (!hasTauriRuntime()) {
    return {
      assetId: payload.assetId,
      quarterTurns: currentAsset.quarterTurns,
      straightenDegrees: currentAsset.straightenDegrees,
      geometryRevision: currentAsset.geometryRevision + 1,
      crop: calculateCenteredCropPreview(currentAsset, payload.aspectRatio),
    };
  }
  return invoke<AssetGeometry>(LIBRARY_COMMANDS.setCrop, { payload });
}

export async function setLibraryAssetGeometry(
  payload: AssetGeometryUpdate,
  currentAsset: BrowseAsset,
): Promise<AssetGeometry> {
  if (!hasTauriRuntime()) {
    return {
      assetId: payload.assetId,
      quarterTurns: currentAsset.quarterTurns,
      straightenDegrees: payload.straightenDegrees,
      geometryRevision: currentAsset.geometryRevision + 1,
      crop: payload.crop,
    };
  }
  return invoke<AssetGeometry>(LIBRARY_COMMANDS.setGeometry, { payload });
}

export async function setLibraryCanvasPosition(payload: CanvasPositionUpdate): Promise<CanvasPositionUpdate> {
  if (!hasTauriRuntime()) return payload;
  return invoke<CanvasPositionUpdate>(LIBRARY_COMMANDS.setCanvasPosition, { payload });
}

export async function setLibraryCanvasPositions(
  payload: CanvasPositionBatchUpdate,
): Promise<CanvasPositionBatchUpdate> {
  if (payload.positions.length === 0 || payload.positions.length > 1_024) {
    throw new RangeError('Canvas position batches must contain between 1 and 1024 images.');
  }
  if (!hasTauriRuntime()) return payload;
  return invoke<CanvasPositionBatchUpdate>(LIBRARY_COMMANDS.setCanvasPositions, { payload });
}

function rotateNormalizedCrop(
  crop: NormalizedCrop | null,
  direction: AssetRotation['direction'],
): NormalizedCrop | null {
  if (!crop) return null;
  if (direction === 'clockwise') {
    return {
      x: 1 - (crop.y + crop.height),
      y: crop.x,
      width: crop.height,
      height: crop.width,
    };
  }
  return {
    x: crop.y,
    y: 1 - (crop.x + crop.width),
    width: crop.height,
    height: crop.width,
  };
}

export function calculateCenteredCropPreview(
  asset: BrowseAsset,
  aspectRatio: number | null,
): NormalizedCrop | null {
  if (aspectRatio === null) return null;
  if (!asset.width || !asset.height) {
    throw new Error('Les dimensions de l’image sont nécessaires pour appliquer ce recadrage.');
  }

  const [width, height] =
    asset.quarterTurns % 2 === 1 ? [asset.height, asset.width] : [asset.width, asset.height];
  const radians = (Math.abs(asset.straightenDegrees) * Math.PI) / 180;
  const sin = Math.sin(radians);
  const cos = Math.cos(radians);
  const cropHeight = Math.min(height / (aspectRatio * sin + cos), width / (aspectRatio * cos + sin));
  const cropWidth = aspectRatio * cropHeight;
  return {
    x: (width - cropWidth) / (2 * width),
    y: (height - cropHeight) / (2 * height),
    width: cropWidth / width,
    height: cropHeight / height,
  };
}

export function fitCropPreviewInsideRotation(
  asset: BrowseAsset,
  crop: NormalizedCrop | null,
  straightenDegrees: number,
): NormalizedCrop | null {
  if (!Number.isFinite(straightenDegrees) || Math.abs(straightenDegrees) > 45) {
    throw new Error('L’angle de redressement doit être compris entre -45° et 45°.');
  }
  if (Math.abs(straightenDegrees) <= Number.EPSILON) return crop;
  if (!asset.width || !asset.height) {
    throw new Error('Les dimensions de l’image sont nécessaires pour le redressement.');
  }
  const [width, height] =
    asset.quarterTurns % 2 === 1 ? [asset.height, asset.width] : [asset.width, asset.height];
  const sourceAspect = width / height;
  const initial = crop ?? calculateCenteredCropPreview({ ...asset, straightenDegrees }, sourceAspect);
  if (!initial || cropFitsStraighten(initial, width, height, straightenDegrees)) {
    return initial;
  }

  let low = 0;
  let high = 1;
  for (let iteration = 0; iteration < 48; iteration += 1) {
    const middle = (low + high) / 2;
    const candidate = scaleCropAboutCenter(initial, Math.max(middle, Number.EPSILON));
    if (cropFitsStraighten(candidate, width, height, straightenDegrees)) {
      low = middle;
    } else {
      high = middle;
    }
  }
  return scaleCropAboutCenter(initial, Math.max(low, Number.EPSILON));
}

function scaleCropAboutCenter(crop: NormalizedCrop, scale: number): NormalizedCrop {
  const centerX = crop.x + crop.width / 2;
  const centerY = crop.y + crop.height / 2;
  const width = crop.width * scale;
  const height = crop.height * scale;
  return {
    x: centerX - width / 2,
    y: centerY - height / 2,
    width,
    height,
  };
}

function cropFitsStraighten(
  crop: NormalizedCrop,
  width: number,
  height: number,
  straightenDegrees: number,
): boolean {
  const centerX = width / 2;
  const centerY = height / 2;
  const radians = (-straightenDegrees * Math.PI) / 180;
  const sin = Math.sin(radians);
  const cos = Math.cos(radians);
  const corners = [
    [crop.x * width, crop.y * height],
    [(crop.x + crop.width) * width, crop.y * height],
    [crop.x * width, (crop.y + crop.height) * height],
    [(crop.x + crop.width) * width, (crop.y + crop.height) * height],
  ] as const;
  return corners.every(([x, y]) => {
    const translatedX = x - centerX;
    const translatedY = y - centerY;
    const rotatedX = cos * translatedX - sin * translatedY + centerX;
    const rotatedY = sin * translatedX + cos * translatedY + centerY;
    return rotatedX >= -1e-9 && rotatedX <= width + 1e-9 && rotatedY >= -1e-9 && rotatedY <= height + 1e-9;
  });
}
