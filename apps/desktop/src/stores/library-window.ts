import type { BrowseAsset } from '@atlas/contracts';

export function mergeBrowseWindowAssets(
  current: ReadonlyArray<BrowseAsset>,
  incoming: ReadonlyArray<BrowseAsset>,
  selectedAssetIds: ReadonlyArray<string>,
): Array<BrowseAsset> {
  const incomingIds = new Set(incoming.map((asset) => asset.assetId));
  const selectedIds = new Set(selectedAssetIds);
  const retainedSelection = current.filter(
    (asset) => selectedIds.has(asset.assetId) && !incomingIds.has(asset.assetId),
  );
  return [...incoming, ...retainedSelection].toSorted((left, right) => left.layoutIndex - right.layoutIndex);
}
