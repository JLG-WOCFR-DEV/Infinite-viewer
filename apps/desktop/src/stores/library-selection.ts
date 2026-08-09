import type { BrowseAsset } from '@atlas/contracts';

export type AssetSelectionMode = 'replace' | 'toggle' | 'range';

export interface AssetSelectionState {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly selectedAssetId: string | null;
  readonly selectedAssetIds: ReadonlyArray<string>;
  readonly selectionAnchorId: string | null;
}

export type AssetSelectionResult = Pick<
  AssetSelectionState,
  'selectedAssetId' | 'selectedAssetIds' | 'selectionAnchorId'
>;

export function applyAssetSelection(
  state: AssetSelectionState,
  assetId: string | null,
  mode: AssetSelectionMode,
): AssetSelectionResult {
  if (assetId === null) {
    return emptySelection();
  }

  if (!state.assets.some((asset) => asset.assetId === assetId)) {
    return currentSelection(state);
  }

  if (mode === 'range') {
    return rangeSelection(state, assetId);
  }

  if (mode === 'toggle') {
    return toggleSelection(state, assetId);
  }

  return {
    selectedAssetId: assetId,
    selectedAssetIds: [assetId],
    selectionAnchorId: assetId,
  };
}

export function moveAssetSelection(
  state: AssetSelectionState,
  delta: number,
  extend: boolean,
): AssetSelectionResult {
  if (state.assets.length === 0) return currentSelection(state);
  const currentIndex = Math.max(
    state.assets.findIndex((asset) => asset.assetId === state.selectedAssetId),
    0,
  );
  const targetIndex = Math.min(Math.max(currentIndex + delta, 0), state.assets.length - 1);
  const target = state.assets[targetIndex];
  return target
    ? applyAssetSelection(state, target.assetId, extend ? 'range' : 'replace')
    : currentSelection(state);
}

export function moveAssetSelectionToBoundary(
  state: AssetSelectionState,
  boundary: 'first' | 'last',
  extend: boolean,
): AssetSelectionResult {
  if (state.assets.length === 0) return currentSelection(state);
  const target = boundary === 'first' ? state.assets[0] : state.assets.at(-1);
  return target
    ? applyAssetSelection(state, target.assetId, extend ? 'range' : 'replace')
    : currentSelection(state);
}

export function selectAllAssets(state: AssetSelectionState): AssetSelectionResult {
  if (state.assets.length === 0) return emptySelection();
  const selectedAssetId = state.selectedAssetId ?? state.assets[0]?.assetId ?? null;
  return {
    selectedAssetId,
    selectedAssetIds: state.assets.map((asset) => asset.assetId),
    selectionAnchorId: state.selectionAnchorId ?? selectedAssetId,
  };
}

function rangeSelection(state: AssetSelectionState, assetId: string): AssetSelectionResult {
  const anchorId = state.selectionAnchorId ?? state.selectedAssetId ?? assetId;
  const anchorIndex = state.assets.findIndex((asset) => asset.assetId === anchorId);
  const targetIndex = state.assets.findIndex((asset) => asset.assetId === assetId);
  const resolvedAnchor = anchorIndex < 0 ? targetIndex : anchorIndex;
  const start = Math.min(resolvedAnchor, targetIndex);
  const end = Math.max(resolvedAnchor, targetIndex);
  return {
    selectedAssetId: assetId,
    selectedAssetIds: state.assets.slice(start, end + 1).map((asset) => asset.assetId),
    selectionAnchorId: anchorId,
  };
}

function toggleSelection(state: AssetSelectionState, assetId: string): AssetSelectionResult {
  const selected = new Set(state.selectedAssetIds);
  if (selected.has(assetId)) {
    selected.delete(assetId);
    const remaining = orderedSelection(state.assets, selected);
    const selectedAssetId = remaining.at(-1) ?? null;
    return {
      selectedAssetId,
      selectedAssetIds: remaining,
      selectionAnchorId: selectedAssetId,
    };
  }

  selected.add(assetId);
  return {
    selectedAssetId: assetId,
    selectedAssetIds: orderedSelection(state.assets, selected),
    selectionAnchorId: assetId,
  };
}

function orderedSelection(
  assets: ReadonlyArray<BrowseAsset>,
  selected: ReadonlySet<string>,
): ReadonlyArray<string> {
  return assets.map((asset) => asset.assetId).filter((candidate) => selected.has(candidate));
}

function currentSelection(state: AssetSelectionState): AssetSelectionResult {
  return {
    selectedAssetId: state.selectedAssetId,
    selectedAssetIds: state.selectedAssetIds,
    selectionAnchorId: state.selectionAnchorId,
  };
}

function emptySelection(): AssetSelectionResult {
  return {
    selectedAssetId: null,
    selectedAssetIds: [],
    selectionAnchorId: null,
  };
}
