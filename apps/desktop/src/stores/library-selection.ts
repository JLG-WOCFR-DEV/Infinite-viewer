import type { BrowseAsset } from '@infinite-viewer/contracts';

export type AssetSelectionMode = 'replace' | 'toggle' | 'range' | 'activate';

export interface AssetSelectionState {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly selectionAnchorLocationKey: string | null;
}

export type AssetSelectionResult = Pick<
  AssetSelectionState,
  'selectedLocationKey' | 'selectedLocationKeys' | 'selectionAnchorLocationKey'
>;

export function applyLocationSelection(
  state: AssetSelectionState,
  locationKey: string | null,
  mode: AssetSelectionMode,
): AssetSelectionResult {
  if (locationKey === null) {
    return emptySelection();
  }

  if (!state.assets.some((asset) => asset.locationKey === locationKey)) {
    return currentSelection(state);
  }

  if (mode === 'activate') {
    if (!state.selectedLocationKeys.includes(locationKey)) return currentSelection(state);
    return {
      selectedLocationKey: locationKey,
      selectedLocationKeys: state.selectedLocationKeys,
      selectionAnchorLocationKey: state.selectionAnchorLocationKey,
    };
  }

  if (mode === 'range') {
    return rangeSelection(state, locationKey);
  }

  if (mode === 'toggle') {
    return toggleSelection(state, locationKey);
  }

  return {
    selectedLocationKey: locationKey,
    selectedLocationKeys: [locationKey],
    selectionAnchorLocationKey: locationKey,
  };
}

export function moveLocationSelection(
  state: AssetSelectionState,
  delta: number,
  extend: boolean,
): AssetSelectionResult {
  if (state.assets.length === 0) return currentSelection(state);
  const currentIndex = Math.max(
    state.assets.findIndex((asset) => asset.locationKey === state.selectedLocationKey),
    0,
  );
  const targetIndex = Math.min(Math.max(currentIndex + delta, 0), state.assets.length - 1);
  const target = state.assets[targetIndex];
  return target
    ? applyLocationSelection(state, target.locationKey, extend ? 'range' : 'replace')
    : currentSelection(state);
}

export function moveLocationSelectionToBoundary(
  state: AssetSelectionState,
  boundary: 'first' | 'last',
  extend: boolean,
): AssetSelectionResult {
  if (state.assets.length === 0) return currentSelection(state);
  const target = boundary === 'first' ? state.assets[0] : state.assets.at(-1);
  return target
    ? applyLocationSelection(state, target.locationKey, extend ? 'range' : 'replace')
    : currentSelection(state);
}

export function moveActiveLocationWithinSelection(
  state: AssetSelectionState,
  delta: number,
): AssetSelectionResult {
  const currentIndex = Math.max(state.selectedLocationKeys.indexOf(state.selectedLocationKey ?? ''), 0);
  const targetIndex = Math.min(
    Math.max(currentIndex + delta, 0),
    Math.max(state.selectedLocationKeys.length - 1, 0),
  );
  return activateSelectedLocationAt(state, targetIndex);
}

export function moveActiveLocationToSelectionBoundary(
  state: AssetSelectionState,
  boundary: 'first' | 'last',
): AssetSelectionResult {
  return activateSelectedLocationAt(
    state,
    boundary === 'first' ? 0 : Math.max(state.selectedLocationKeys.length - 1, 0),
  );
}

export function selectAllAssets(state: AssetSelectionState): AssetSelectionResult {
  if (state.assets.length === 0) return emptySelection();
  const selectedLocationKey = state.selectedLocationKey ?? state.assets[0]?.locationKey ?? null;
  return {
    selectedLocationKey,
    selectedLocationKeys: state.assets.map((asset) => asset.locationKey),
    selectionAnchorLocationKey: state.selectionAnchorLocationKey ?? selectedLocationKey,
  };
}

function rangeSelection(state: AssetSelectionState, locationKey: string): AssetSelectionResult {
  const anchorKey = state.selectionAnchorLocationKey ?? state.selectedLocationKey ?? locationKey;
  const anchorIndex = state.assets.findIndex((asset) => asset.locationKey === anchorKey);
  const targetIndex = state.assets.findIndex((asset) => asset.locationKey === locationKey);
  const resolvedAnchor = anchorIndex < 0 ? targetIndex : anchorIndex;
  const start = Math.min(resolvedAnchor, targetIndex);
  const end = Math.max(resolvedAnchor, targetIndex);
  return {
    selectedLocationKey: locationKey,
    selectedLocationKeys: state.assets.slice(start, end + 1).map((asset) => asset.locationKey),
    selectionAnchorLocationKey: anchorKey,
  };
}

function toggleSelection(state: AssetSelectionState, locationKey: string): AssetSelectionResult {
  const selected = new Set(state.selectedLocationKeys);
  if (selected.has(locationKey)) {
    selected.delete(locationKey);
    const remaining = orderedSelection(state.assets, selected);
    const selectedLocationKey = remaining.at(-1) ?? null;
    return {
      selectedLocationKey,
      selectedLocationKeys: remaining,
      selectionAnchorLocationKey: selectedLocationKey,
    };
  }

  selected.add(locationKey);
  return {
    selectedLocationKey: locationKey,
    selectedLocationKeys: orderedSelection(state.assets, selected),
    selectionAnchorLocationKey: locationKey,
  };
}

function orderedSelection(
  assets: ReadonlyArray<BrowseAsset>,
  selected: ReadonlySet<string>,
): ReadonlyArray<string> {
  const ordered: string[] = [];
  for (const asset of assets) {
    if (selected.has(asset.locationKey)) ordered.push(asset.locationKey);
  }
  return ordered;
}

function currentSelection(state: AssetSelectionState): AssetSelectionResult {
  return {
    selectedLocationKey: state.selectedLocationKey,
    selectedLocationKeys: state.selectedLocationKeys,
    selectionAnchorLocationKey: state.selectionAnchorLocationKey,
  };
}

function activateSelectedLocationAt(state: AssetSelectionState, index: number): AssetSelectionResult {
  const selectedLocationKey = state.selectedLocationKeys[index];
  if (!selectedLocationKey) return currentSelection(state);
  return {
    selectedLocationKey,
    selectedLocationKeys: state.selectedLocationKeys,
    selectionAnchorLocationKey: state.selectionAnchorLocationKey,
  };
}

function emptySelection(): AssetSelectionResult {
  return {
    selectedLocationKey: null,
    selectedLocationKeys: [],
    selectionAnchorLocationKey: null,
  };
}
