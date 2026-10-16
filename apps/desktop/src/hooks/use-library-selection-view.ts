import type { BrowseAsset } from '@infinite-viewer/contracts';
import { browseItemId, type BrowseDisplayAsset } from '../browse-display-asset';
import { useMemo } from 'react';

export interface LibrarySelectionView {
  readonly selectedAsset: BrowseAsset | null;
  readonly selectedAssets: ReadonlyArray<BrowseAsset>;
  readonly selectedContentAssets: ReadonlyArray<BrowseAsset>;
  readonly selectedLocationCount: number;
  readonly unresolvedSelectedCount: number;
  readonly selectionFullyResident: boolean;
}

export function createLibrarySelectionView(
  assets: ReadonlyArray<BrowseDisplayAsset>,
  selectedLocationKey: string | null,
  selectedLocationKeys: ReadonlyArray<string>,
): LibrarySelectionView {
  const assetsByLocation = new Map(assets.map((asset) => [browseItemId(asset), asset]));
  const selectedAssets = selectedLocationKeys.flatMap((locationKey) => {
    const asset = assetsByLocation.get(locationKey);
    return asset ? [asset] : [];
  });
  const unresolvedSelectedCount = selectedLocationKeys.length - selectedAssets.length;
  return {
    selectedAsset: selectedLocationKey ? (assetsByLocation.get(selectedLocationKey) ?? null) : null,
    selectedAssets,
    selectedContentAssets: [...new Map(selectedAssets.map((asset) => [asset.assetId, asset])).values()],
    selectedLocationCount: selectedLocationKeys.length,
    unresolvedSelectedCount,
    selectionFullyResident: unresolvedSelectedCount === 0,
  };
}

export function useLibrarySelectionView(
  assets: ReadonlyArray<BrowseDisplayAsset>,
  selectedLocationKey: string | null,
  selectedLocationKeys: ReadonlyArray<string>,
): LibrarySelectionView {
  return useMemo(
    () => createLibrarySelectionView(assets, selectedLocationKey, selectedLocationKeys),
    [assets, selectedLocationKey, selectedLocationKeys],
  );
}
