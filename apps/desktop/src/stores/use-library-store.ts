import type {
  AssetClassification,
  AssetGeometry,
  BrowseAsset,
  CanvasRect,
  BrowseLocationsPage,
  BrowsePage,
  ScanIssue,
  ScanProgress,
  ScanFolderResult,
} from '@infinite-viewer/contracts';
import { create } from 'zustand';

import {
  browseViewFromSession,
  type BrowseViewSnapshot,
  type TemporaryLibraryPhotoSession,
} from '../temporary-library-photo';

import type { LibraryScanSummary } from '../scan-summary';
import {
  applyLocationSelection,
  applyLocationSet,
  moveActiveLocationToSelectionBoundary,
  removeResidentLocation as dropResidentLocation,
  moveActiveLocationWithinSelection,
  moveLocationSelection,
  moveLocationSelectionToBoundary,
  orderedSelectionKeys,
  selectAllAssets,
  type AssetSelectionMode,
} from './library-selection';
import { extendOrderedLocationKeys, mergeBrowseWindowAssets } from './library-window';

export type { AssetSelectionMode } from './library-selection';

export type LibraryStatus = 'idle' | 'selecting' | 'scanning' | 'ready' | 'error';

interface LibraryState {
  readonly status: LibraryStatus;
  readonly rootId: string | null;
  readonly rootPath: string | null;
  readonly catalogTotal: number;
  readonly total: number;
  readonly windowOffset: number;
  readonly windowLimit: number;
  readonly catalogRevision: number;
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly issues: ReadonlyArray<ScanIssue>;
  readonly scanProgress: ScanProgress | null;
  readonly scanSummary: LibraryScanSummary | null;
  readonly error: string | null;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly selectionAnchorLocationKey: string | null;
  readonly orderedLocationKeys: ReadonlyArray<string>;
  readonly temporaryLibraryPhoto: TemporaryLibraryPhotoSession | null;
  readonly setStatus: (status: LibraryStatus) => void;
  readonly clearLibrary: (expectedRootId: string) => void;
  readonly setScanProgress: (progress: ScanProgress | null) => void;
  readonly setLibrary: (payload: {
    rootId: string;
    rootPath: string;
    total: number;
    offset: number;
    assets: ReadonlyArray<BrowseAsset>;
    issues: ReadonlyArray<ScanIssue>;
    scanSummary?: LibraryScanSummary | null;
  }) => void;
  readonly setBrowseWindow: (page: BrowsePage, expectedCatalogRevision: number) => void;
  readonly setBrowseView: (page: BrowsePage, expectedCatalogRevision: number) => void;
  readonly setFocusWindow: (page: BrowsePage, expectedCatalogRevision: number) => void;
  readonly beginTemporaryLibraryPhoto: (session: TemporaryLibraryPhotoSession) => void;
  readonly finishTemporaryLibraryPhoto: (restored: BrowseViewSnapshot | null) => void;
  readonly reconcileRenameRefresh: (page: BrowsePage, renamed: BrowseLocationsPage) => void;
  readonly reconcileWatchRescan: (rootId: string, catalogTotal: number) => void;
  readonly completeSourceScan: (scan: ScanFolderResult, catalogTotal: number) => void;
  readonly invalidateBrowse: () => void;
  readonly removeResidentLocation: (locationKey: string) => void;
  readonly setError: (error: string) => void;
  readonly selectLocation: (locationKey: string | null, mode?: AssetSelectionMode) => void;
  readonly selectLocationSet: (locationKeys: ReadonlyArray<string>, mode?: 'replace' | 'add') => void;
  readonly moveSelection: (delta: number, extend: boolean) => void;
  readonly moveSelectionToBoundary: (boundary: 'first' | 'last', extend: boolean) => void;
  readonly moveActiveWithinSelection: (delta: number) => void;
  readonly moveActiveToSelectionBoundary: (boundary: 'first' | 'last') => void;
  readonly selectAll: () => void;
  readonly setOrderedLocationKeys: (keys: ReadonlyArray<string>) => void;
  readonly markPreviewCached: (locationKey: string, cachePath: string | null) => void;
  readonly updateClassification: (payload: AssetClassification) => void;
  readonly updateClassifications: (payloads: ReadonlyArray<AssetClassification>) => void;
  readonly updateGeometry: (payload: AssetGeometry) => void;
  readonly updateGeometries: (payloads: ReadonlyArray<AssetGeometry>) => void;
  readonly updateCanvasPosition: (locationKey: string, rect: CanvasRect | null) => void;
  readonly updateCanvasPositions: (
    positions: ReadonlyArray<{ readonly locationKey: string; readonly rect: CanvasRect | null }>,
  ) => void;
}

export const useLibraryStore = create<LibraryState>((set) => ({
  status: 'idle',
  rootId: null,
  rootPath: null,
  catalogTotal: 0,
  total: 0,
  windowOffset: 0,
  windowLimit: 0,
  catalogRevision: 0,
  assets: [],
  issues: [],
  scanProgress: null,
  scanSummary: null,
  error: null,
  selectedLocationKey: null,
  selectedLocationKeys: [],
  selectionAnchorLocationKey: null,
  orderedLocationKeys: [],
  temporaryLibraryPhoto: null,
  clearLibrary: (expectedRootId) =>
    set((state) =>
      state.rootId?.toLowerCase() === expectedRootId.toLowerCase()
        ? {
            status: 'idle',
            rootId: null,
            rootPath: null,
            catalogTotal: 0,
            total: 0,
            windowOffset: 0,
            windowLimit: 0,
            assets: [],
            issues: [],
            scanProgress: null,
            scanSummary: null,
            error: null,
            selectedLocationKey: null,
            selectedLocationKeys: [],
            selectionAnchorLocationKey: null,
            orderedLocationKeys: [],
            temporaryLibraryPhoto: null,
            catalogRevision: state.catalogRevision + 1,
          }
        : {},
    ),
  setStatus: (status) =>
    set({
      status,
      error: null,
      scanProgress: null,
      ...(status === 'idle' || status === 'selecting' || status === 'scanning' ? { scanSummary: null } : {}),
    }),
  setScanProgress: (scanProgress) => set({ scanProgress }),
  setLibrary: ({ rootId, rootPath, total, offset, assets, issues, scanSummary = null }) =>
    set({
      status: 'ready',
      rootId,
      rootPath,
      catalogTotal: total,
      total,
      windowOffset: offset,
      windowLimit: assets.length,
      catalogRevision: 0,
      assets,
      issues,
      scanProgress: null,
      scanSummary,
      error: null,
      selectedLocationKey: assets[0]?.locationKey ?? null,
      selectedLocationKeys: assets[0] ? [assets[0].locationKey] : [],
      selectionAnchorLocationKey: assets[0]?.locationKey ?? null,
      orderedLocationKeys: assets.map((asset) => asset.locationKey),
      temporaryLibraryPhoto: null,
    }),
  setBrowseWindow: (page, expectedCatalogRevision) =>
    set((state) => {
      if (state.temporaryLibraryPhoto) return {};
      if (state.rootId !== page.rootId || state.catalogRevision !== expectedCatalogRevision) return {};
      return {
        total: page.total,
        windowOffset: page.offset,
        windowLimit: page.assets.length,
        assets: mergeBrowseWindowAssets(state.assets, page.assets, state.selectedLocationKeys),
        orderedLocationKeys: extendOrderedLocationKeys(state.orderedLocationKeys, page.assets),
      };
    }),
  setBrowseView: (page, expectedCatalogRevision) =>
    set((state) => {
      if (state.temporaryLibraryPhoto) return {};
      if (state.rootId !== page.rootId || state.catalogRevision !== expectedCatalogRevision) return {};
      const pageKeys = page.assets.map((asset) => asset.locationKey);
      const knownOrdered = new Set(state.orderedLocationKeys);
      const orderedStillComplete =
        state.orderedLocationKeys.length === page.total && pageKeys.every((key) => knownOrdered.has(key));
      const orderedLocationKeys = orderedStillComplete ? state.orderedLocationKeys : pageKeys;
      const retainable = new Set(orderedLocationKeys);
      const retainedSelection = state.selectedLocationKeys.filter((key) => retainable.has(key));
      const selectedLocationKey =
        state.selectedLocationKey && retainable.has(state.selectedLocationKey)
          ? state.selectedLocationKey
          : (page.assets[0]?.locationKey ?? null);
      return {
        total: page.total,
        windowOffset: page.offset,
        windowLimit: page.assets.length,
        assets: page.assets,
        selectedLocationKey,
        selectedLocationKeys:
          retainedSelection.length > 0 ? retainedSelection : selectedLocationKey ? [selectedLocationKey] : [],
        selectionAnchorLocationKey: selectedLocationKey,
        orderedLocationKeys,
      };
    }),
  setFocusWindow: (page, expectedCatalogRevision) =>
    set((state) => {
      if (state.rootId !== page.rootId || state.catalogRevision !== expectedCatalogRevision) return {};
      const residentStart = state.windowOffset;
      const residentEnd = residentStart + state.windowLimit;
      const selectedKeys = new Set(state.selectedLocationKeys);
      const merged = new Map<string, BrowseAsset>();
      for (const asset of state.assets) {
        const isResident = asset.layoutIndex >= residentStart && asset.layoutIndex < residentEnd;
        if (isResident || selectedKeys.has(asset.locationKey)) merged.set(asset.locationKey, asset);
      }
      for (const asset of page.assets) merged.set(asset.locationKey, asset);
      return {
        total: page.total,
        assets: [...merged.values()].toSorted((left, right) => left.layoutIndex - right.layoutIndex),
        orderedLocationKeys: extendOrderedLocationKeys(state.orderedLocationKeys, page.assets),
      };
    }),
  beginTemporaryLibraryPhoto: (session) =>
    set((state) => (state.temporaryLibraryPhoto ? {} : { temporaryLibraryPhoto: session })),
  finishTemporaryLibraryPhoto: (restored) =>
    set((state) => {
      const session = state.temporaryLibraryPhoto;
      if (!session) return {};
      const view = restored ?? browseViewFromSession(session);
      return {
        temporaryLibraryPhoto: null,
        total: view.total,
        windowOffset: view.windowOffset,
        windowLimit: view.windowLimit,
        assets: view.assets,
        selectedLocationKey: view.selectedLocationKey,
        selectedLocationKeys: view.selectedLocationKeys,
        selectionAnchorLocationKey: view.selectionAnchorLocationKey,
        orderedLocationKeys: view.orderedLocationKeys,
      };
    }),
  reconcileRenameRefresh: (page, renamed) =>
    set((state) => {
      if (state.rootId !== page.rootId || state.rootId !== renamed.rootId) return {};
      const merged = new Map(
        mergeBrowseWindowAssets(state.assets, page.assets, state.selectedLocationKeys).map((asset) => [
          asset.locationKey,
          asset,
        ]),
      );
      const selected = new Set(state.selectedLocationKeys);
      for (const asset of renamed.assets) {
        if (selected.has(asset.locationKey) || merged.has(asset.locationKey)) {
          merged.set(asset.locationKey, asset);
        }
      }
      return {
        total: page.total,
        windowOffset: page.offset,
        windowLimit: page.assets.length,
        assets: [...merged.values()].toSorted((left, right) => left.layoutIndex - right.layoutIndex),
        catalogRevision: state.catalogRevision + 1,
      };
    }),
  reconcileWatchRescan: (rootId, catalogTotal) =>
    set((state) => {
      if (state.rootId !== rootId) return {};
      return {
        catalogTotal,
        catalogRevision: state.catalogRevision + 1,
      };
    }),
  completeSourceScan: (scan, catalogTotal) =>
    set((state) => {
      if (state.rootId !== scan.rootId) return {};
      return {
        status: 'ready',
        catalogTotal,
        catalogRevision: state.catalogRevision + 1,
        issues: scan.issues,
        scanProgress: null,
        scanSummary: {
          discoveredCount: scan.discoveredCount,
          skippedCount: scan.skippedCount,
          removedLocationCount: scan.removedLocationCount,
          recoveredFromScanId: scan.recoveredFromScanId,
        },
        error: null,
      };
    }),
  invalidateBrowse: () => set((state) => ({ catalogRevision: state.catalogRevision + 1 })),
  removeResidentLocation: (locationKey) => set((state) => dropResidentLocation(state, locationKey) ?? state),
  setError: (error) => set({ status: 'error', error, scanProgress: null, scanSummary: null }),
  selectLocation: (locationKey, mode = 'replace') =>
    set((state) => applyLocationSelection(state, locationKey, mode)),
  selectLocationSet: (locationKeys, mode = 'replace') =>
    set((state) => {
      const ordered = orderedSelectionKeys(state);
      const extras = locationKeys.filter((key) => !ordered.includes(key));
      const selection = applyLocationSet(state, locationKeys, mode);
      return extras.length > 0 ? { ...selection, orderedLocationKeys: [...ordered, ...extras] } : selection;
    }),
  moveSelection: (delta, extend) => set((state) => moveLocationSelection(state, delta, extend)),
  moveSelectionToBoundary: (boundary, extend) =>
    set((state) => moveLocationSelectionToBoundary(state, boundary, extend)),
  moveActiveWithinSelection: (delta) => set((state) => moveActiveLocationWithinSelection(state, delta)),
  moveActiveToSelectionBoundary: (boundary) =>
    set((state) => moveActiveLocationToSelectionBoundary(state, boundary)),
  selectAll: () => set((state) => selectAllAssets(state)),
  setOrderedLocationKeys: (orderedLocationKeys) => set({ orderedLocationKeys }),
  markPreviewCached: (locationKey, cachePath) =>
    set((state) => ({
      assets: state.assets.map((asset) =>
        asset.locationKey === locationKey ? { ...asset, previewCachePath: cachePath } : asset,
      ),
    })),
  updateClassification: (payload) =>
    set((state) => ({
      assets: state.assets.map((asset) =>
        asset.assetId === payload.assetId
          ? {
              ...asset,
              rating: payload.rating,
              favorite: payload.favorite,
              label: payload.label,
            }
          : asset,
      ),
      catalogRevision: state.catalogRevision + 1,
    })),
  updateClassifications: (payloads) =>
    set((state) => {
      const updates = new Map(payloads.map((payload) => [payload.assetId, payload]));
      return {
        assets: state.assets.map((asset) => {
          const payload = updates.get(asset.assetId);
          return payload
            ? {
                ...asset,
                rating: payload.rating,
                favorite: payload.favorite,
                label: payload.label,
              }
            : asset;
        }),
        catalogRevision: state.catalogRevision + 1,
      };
    }),
  updateGeometry: (payload) =>
    set((state) => ({
      assets: state.assets.map((asset) =>
        asset.assetId === payload.assetId
          ? {
              ...asset,
              quarterTurns: payload.quarterTurns,
              straightenDegrees: payload.straightenDegrees,
              geometryRevision: payload.geometryRevision,
              crop: payload.crop,
              previewCachePath: null,
            }
          : asset,
      ),
    })),
  updateGeometries: (payloads) =>
    set((state) => {
      const updates = new Map(payloads.map((payload) => [payload.assetId, payload]));
      return {
        assets: state.assets.map((asset) => {
          const payload = updates.get(asset.assetId);
          return payload
            ? {
                ...asset,
                quarterTurns: payload.quarterTurns,
                straightenDegrees: payload.straightenDegrees,
                geometryRevision: payload.geometryRevision,
                crop: payload.crop,
                previewCachePath: null,
              }
            : asset;
        }),
      };
    }),
  updateCanvasPosition: (locationKey, canvasRect) =>
    set((state) => ({
      assets: state.assets.map((asset) =>
        asset.locationKey === locationKey ? { ...asset, canvasRect } : asset,
      ),
    })),
  updateCanvasPositions: (positions) =>
    set((state) => {
      const positionsByLocation = new Map(
        positions.map((position) => [position.locationKey, position.rect] as const),
      );
      return {
        assets: state.assets.map((asset) =>
          positionsByLocation.has(asset.locationKey)
            ? { ...asset, canvasRect: positionsByLocation.get(asset.locationKey) ?? null }
            : asset,
        ),
      };
    }),
}));
