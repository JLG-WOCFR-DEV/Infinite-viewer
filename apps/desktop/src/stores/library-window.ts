import type { BrowseAsset } from '@atlas/contracts';

export function mergeBrowseWindowAssets(
  current: ReadonlyArray<BrowseAsset>,
  incoming: ReadonlyArray<BrowseAsset>,
  selectedLocationKeys: ReadonlyArray<string>,
): Array<BrowseAsset> {
  const incomingKeys = new Set(incoming.map((asset) => asset.locationKey));
  const selectedKeys = new Set(selectedLocationKeys);
  const retainedSelection = current.filter(
    (asset) => selectedKeys.has(asset.locationKey) && !incomingKeys.has(asset.locationKey),
  );
  return [...incoming, ...retainedSelection].toSorted((left, right) => left.layoutIndex - right.layoutIndex);
}
