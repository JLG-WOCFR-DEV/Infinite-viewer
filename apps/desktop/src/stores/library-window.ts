import type { BrowseAsset } from '@infinite-viewer/contracts';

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

/** Grows a bounded identity snapshot with keys that a later page actually loaded. */
export function extendOrderedLocationKeys(
  existing: ReadonlyArray<string>,
  incoming: ReadonlyArray<BrowseAsset>,
): ReadonlyArray<string> {
  if (existing.length === 0 || incoming.length === 0) return existing;
  const known = new Set(existing);
  const additions = incoming
    .filter((asset) => !known.has(asset.locationKey))
    .toSorted((left, right) => left.layoutIndex - right.layoutIndex)
    .map((asset) => asset.locationKey);
  return additions.length === 0 ? existing : [...existing, ...additions];
}
