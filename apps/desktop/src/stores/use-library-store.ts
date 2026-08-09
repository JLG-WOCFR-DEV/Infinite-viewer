import type {
  AssetClassification,
  AssetGeometry,
  BrowseAsset,
  BrowsePage,
  ScanIssue,
  ScanProgress,
} from '@atlas/contracts';
import { create } from 'zustand';

import {
  applyAssetSelection,
  moveAssetSelection,
  moveAssetSelectionToBoundary,
  selectAllAssets,
  type AssetSelectionMode,
} from './library-selection';
import { mergeBrowseWindowAssets } from './library-window';

export type { AssetSelectionMode } from './library-selection';

export type LibraryStatus = 'idle' | 'selecting' | 'scanning' | 'ready' | 'error';

interface LibraryState {
  readonly status: LibraryStatus;
  readonly rootId: string | null;
  readonly rootPath: string | null;
  readonly total: number;
  readonly windowOffset: number;
  readonly windowLimit: number;
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly issues: ReadonlyArray<ScanIssue>;
  readonly scanProgress: ScanProgress | null;
  readonly error: string | null;
  readonly selectedAssetId: string | null;
  readonly selectedAssetIds: ReadonlyArray<string>;
  readonly selectionAnchorId: string | null;
  readonly setStatus: (status: LibraryStatus) => void;
  readonly setScanProgress: (progress: ScanProgress | null) => void;
  readonly setLibrary: (payload: {
    rootId: string;
    rootPath: string;
    total: number;
    offset: number;
    assets: ReadonlyArray<BrowseAsset>;
    issues: ReadonlyArray<ScanIssue>;
  }) => void;
  readonly setBrowseWindow: (page: BrowsePage) => void;
  readonly setFocusWindow: (page: BrowsePage) => void;
  readonly setError: (error: string) => void;
  readonly selectAsset: (assetId: string | null, mode?: AssetSelectionMode) => void;
  readonly moveSelection: (delta: number, extend: boolean) => void;
  readonly moveSelectionToBoundary: (boundary: 'first' | 'last', extend: boolean) => void;
  readonly selectAll: () => void;
  readonly markPreviewCached: (assetId: string, cachePath: string | null) => void;
  readonly updateClassification: (payload: AssetClassification) => void;
  readonly updateClassifications: (payloads: ReadonlyArray<AssetClassification>) => void;
  readonly updateGeometry: (payload: AssetGeometry) => void;
  readonly updateGeometries: (payloads: ReadonlyArray<AssetGeometry>) => void;
}

export const useLibraryStore = create<LibraryState>((set) => ({
  status: 'idle',
  rootId: null,
  rootPath: null,
  total: 0,
  windowOffset: 0,
  windowLimit: 0,
  assets: [],
  issues: [],
  scanProgress: null,
  error: null,
  selectedAssetId: null,
  selectedAssetIds: [],
  selectionAnchorId: null,
  setStatus: (status) => set({ status, error: null, scanProgress: null }),
  setScanProgress: (scanProgress) => set({ scanProgress }),
  setLibrary: ({ rootId, rootPath, total, offset, assets, issues }) =>
    set({
      status: 'ready',
      rootId,
      rootPath,
      total,
      windowOffset: offset,
      windowLimit: assets.length,
      assets,
      issues,
      scanProgress: null,
      error: null,
      selectedAssetId: assets[0]?.assetId ?? null,
      selectedAssetIds: assets[0] ? [assets[0].assetId] : [],
      selectionAnchorId: assets[0]?.assetId ?? null,
    }),
  setBrowseWindow: (page) =>
    set((state) => {
      if (state.rootId !== page.rootId) return {};
      return {
        total: page.total,
        windowOffset: page.offset,
        windowLimit: page.assets.length,
        assets: mergeBrowseWindowAssets(state.assets, page.assets, state.selectedAssetIds),
      };
    }),
  setFocusWindow: (page) =>
    set((state) => {
      if (state.rootId !== page.rootId) return {};
      const residentStart = state.windowOffset;
      const residentEnd = residentStart + state.windowLimit;
      const selectedIds = new Set(state.selectedAssetIds);
      const merged = new Map<string, BrowseAsset>();
      for (const asset of state.assets) {
        const isResident = asset.layoutIndex >= residentStart && asset.layoutIndex < residentEnd;
        if (isResident || selectedIds.has(asset.assetId)) merged.set(asset.assetId, asset);
      }
      for (const asset of page.assets) merged.set(asset.assetId, asset);
      return {
        total: page.total,
        assets: [...merged.values()].toSorted((left, right) => left.layoutIndex - right.layoutIndex),
      };
    }),
  setError: (error) => set({ status: 'error', error, scanProgress: null }),
  selectAsset: (assetId, mode = 'replace') => set((state) => applyAssetSelection(state, assetId, mode)),
  moveSelection: (delta, extend) => set((state) => moveAssetSelection(state, delta, extend)),
  moveSelectionToBoundary: (boundary, extend) =>
    set((state) => moveAssetSelectionToBoundary(state, boundary, extend)),
  selectAll: () => set((state) => selectAllAssets(state)),
  markPreviewCached: (assetId, cachePath) =>
    set((state) => ({
      assets: state.assets.map((asset) =>
        asset.assetId === assetId ? { ...asset, previewCachePath: cachePath } : asset,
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
}));
