import type { BrowseAsset, BrowseLocationsPage } from '@infinite-viewer/contracts';

export type ReadClassificationLocations = (
  rootId: string,
  locationKeys: ReadonlyArray<string>,
) => Promise<BrowseLocationsPage>;

export function uniqueContentAssets(assets: ReadonlyArray<BrowseAsset>): ReadonlyArray<BrowseAsset> {
  return [...new Map(assets.map((asset) => [asset.assetId, asset])).values()];
}

export async function resolveClassificationTargets(
  input: {
    readonly rootId: string | null;
    readonly selectedLocationKeys: ReadonlyArray<string>;
    readonly residentAssets: ReadonlyArray<BrowseAsset>;
  },
  readLocations: ReadClassificationLocations,
): Promise<ReadonlyArray<BrowseAsset>> {
  const { rootId, selectedLocationKeys, residentAssets } = input;
  if (selectedLocationKeys.length === 0) return [];

  const residentByLocation = new Map(residentAssets.map((asset) => [asset.locationKey, asset]));
  const residentSelected = selectedLocationKeys.flatMap((locationKey) => {
    const asset = residentByLocation.get(locationKey);
    return asset ? [asset] : [];
  });
  if (residentSelected.length === selectedLocationKeys.length) {
    return uniqueContentAssets(residentSelected);
  }
  if (!rootId) {
    throw new Error('Impossible de classer une sélection hors page sans bibliothèque ouverte.');
  }

  const page = await readLocations(rootId, selectedLocationKeys);
  const requested = new Set(selectedLocationKeys);
  const returned = new Set(page.assets.map((asset) => asset.locationKey));
  if (
    page.rootId !== rootId ||
    returned.size !== requested.size ||
    [...requested].some((locationKey) => !returned.has(locationKey))
  ) {
    throw new Error(
      'Impossible d’appliquer le classement à toute la sélection : le catalogue n’a pas renvoyé toutes les identités.',
    );
  }
  return uniqueContentAssets(page.assets);
}
