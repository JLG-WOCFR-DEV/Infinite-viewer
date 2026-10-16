import type { BrowseAsset, SourceQueryItem } from '@infinite-viewer/contracts';

/** The display identity travels beside the unchanged catalogue/file identities. */
export interface BrowseDisplayAsset extends BrowseAsset {
  readonly displayItemId?: string;
}

export function browseItemId(asset: {
  readonly locationKey: string;
  readonly displayItemId?: string;
}): string {
  return asset.displayItemId ?? asset.locationKey;
}

export function sourceQueryDisplayAssets(
  items: ReadonlyArray<SourceQueryItem>,
): ReadonlyArray<BrowseDisplayAsset> {
  return items.map(({ itemId, asset }) => ({ ...asset, displayItemId: itemId }));
}
