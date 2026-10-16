import type { BrowseAsset } from '@infinite-viewer/contracts';
import { browseItemId, type BrowseDisplayAsset } from '../browse-display-asset';

export type AssetSelectionMode = 'replace' | 'toggle' | 'range' | 'activate';

export interface AssetSelectionState {
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
  readonly orderedLocationKeys?: ReadonlyArray<string>;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly selectionAnchorLocationKey: string | null;
}

export type AssetSelectionResult = Pick<
  AssetSelectionState,
  'selectedLocationKey' | 'selectedLocationKeys' | 'selectionAnchorLocationKey'
>;

export function orderedSelectionKeys(state: AssetSelectionState): ReadonlyArray<string> {
  return state.orderedLocationKeys && state.orderedLocationKeys.length > 0
    ? state.orderedLocationKeys
    : state.assets.map(browseItemId);
}

function locationIsKnown(state: AssetSelectionState, locationKey: string): boolean {
  if (orderedSelectionKeys(state).includes(locationKey)) return true;
  return state.assets.some((asset) => browseItemId(asset) === locationKey);
}

export interface ResidentLocationRemoval {
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly total: number;
  readonly catalogTotal: number;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly selectionAnchorLocationKey: string | null;
  readonly catalogRevision: number;
}

export function removeResidentLocation(
  state: {
    readonly assets: ReadonlyArray<BrowseAsset>;
    readonly total: number;
    readonly catalogTotal: number;
    readonly selectedLocationKey: string | null;
    readonly selectedLocationKeys: ReadonlyArray<string>;
    readonly selectionAnchorLocationKey: string | null;
    readonly catalogRevision: number;
  },
  locationKey: string,
): ResidentLocationRemoval | null {
  const removedIndex = state.assets.findIndex((asset) => asset.locationKey === locationKey);
  if (removedIndex < 0) return null;
  const remaining = state.assets.filter((asset) => asset.locationKey !== locationKey);
  const nextAsset = remaining[removedIndex] ?? remaining[removedIndex - 1] ?? null;
  const selectedLocationKey = nextAsset?.locationKey ?? null;
  return {
    assets: remaining,
    total: Math.max(state.total - 1, remaining.length),
    catalogTotal: Math.max(state.catalogTotal - 1, 0),
    selectedLocationKey,
    selectedLocationKeys: selectedLocationKey ? [selectedLocationKey] : [],
    selectionAnchorLocationKey: selectedLocationKey,
    catalogRevision: state.catalogRevision + 1,
  };
}

export function applyLocationSet(
  state: AssetSelectionState,
  locationKeys: ReadonlyArray<string>,
  mode: 'replace' | 'add' = 'replace',
): AssetSelectionResult {
  const ordered = orderedSelectionKeys(state);
  const known = new Set(ordered);
  const extras = locationKeys.filter((key) => !known.has(key));
  const nextOrdered = extras.length > 0 ? [...ordered, ...extras] : ordered;
  // Every requested key is already known or appended above; another membership scan is quadratic.
  const selected = locationKeys;
  if (selected.length === 0) {
    return mode === 'replace' ? emptySelection() : currentSelection(state);
  }
  const nextSelected =
    mode === 'add' ? new Set([...state.selectedLocationKeys, ...selected]) : new Set(selected);
  const active = selected[0];
  if (!active) return currentSelection(state);
  return {
    selectedLocationKey: active,
    selectedLocationKeys: orderedSelection(nextOrdered, nextSelected),
    selectionAnchorLocationKey: active,
  };
}

export function applyLocationSelection(
  state: AssetSelectionState,
  locationKey: string | null,
  mode: AssetSelectionMode,
): AssetSelectionResult {
  if (locationKey === null) {
    return emptySelection();
  }

  if (!locationIsKnown(state, locationKey)) {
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
  const keys = orderedSelectionKeys(state);
  if (keys.length === 0) return currentSelection(state);
  const currentIndex = Math.max(
    keys.findIndex((key) => key === state.selectedLocationKey),
    0,
  );
  const targetIndex = Math.min(Math.max(currentIndex + delta, 0), keys.length - 1);
  const target = keys[targetIndex];
  return target
    ? applyLocationSelection(state, target, extend ? 'range' : 'replace')
    : currentSelection(state);
}

export function moveLocationSelectionToBoundary(
  state: AssetSelectionState,
  boundary: 'first' | 'last',
  extend: boolean,
): AssetSelectionResult {
  const keys = orderedSelectionKeys(state);
  if (keys.length === 0) return currentSelection(state);
  const target = boundary === 'first' ? keys[0] : keys.at(-1);
  return target
    ? applyLocationSelection(state, target, extend ? 'range' : 'replace')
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
  const keys = orderedSelectionKeys(state);
  if (keys.length === 0) return emptySelection();
  const selectedLocationKey = state.selectedLocationKey ?? keys[0] ?? null;
  return {
    selectedLocationKey,
    selectedLocationKeys: [...keys],
    selectionAnchorLocationKey: state.selectionAnchorLocationKey ?? selectedLocationKey,
  };
}

function rangeSelection(state: AssetSelectionState, locationKey: string): AssetSelectionResult {
  const keys = orderedSelectionKeys(state);
  const anchorKey = state.selectionAnchorLocationKey ?? state.selectedLocationKey ?? locationKey;
  const anchorIndex = keys.findIndex((key) => key === anchorKey);
  const targetIndex = keys.findIndex((key) => key === locationKey);
  // A stale ordered catalogue can omit a resident asset. Slicing from -1 would clear the selection.
  if (targetIndex < 0) {
    return {
      selectedLocationKey: locationKey,
      selectedLocationKeys: [locationKey],
      selectionAnchorLocationKey: locationKey,
    };
  }
  const resolvedAnchor = anchorIndex < 0 ? targetIndex : anchorIndex;
  const start = Math.min(resolvedAnchor, targetIndex);
  const end = Math.max(resolvedAnchor, targetIndex);
  return {
    selectedLocationKey: locationKey,
    selectedLocationKeys: keys.slice(start, end + 1),
    selectionAnchorLocationKey: anchorKey,
  };
}

function toggleSelection(state: AssetSelectionState, locationKey: string): AssetSelectionResult {
  const selected = new Set(state.selectedLocationKeys);
  if (selected.has(locationKey)) {
    selected.delete(locationKey);
    const remaining = orderedSelection(orderedSelectionKeys(state), selected);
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
    selectedLocationKeys: orderedSelection(orderedSelectionKeys(state), selected),
    selectionAnchorLocationKey: locationKey,
  };
}

function orderedSelection(keys: ReadonlyArray<string>, selected: ReadonlySet<string>): ReadonlyArray<string> {
  return keys.filter((key) => selected.has(key));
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
