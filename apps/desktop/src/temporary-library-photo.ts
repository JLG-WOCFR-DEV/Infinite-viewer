import type {
  BrowseAsset,
  BrowseClassificationFilter,
  BrowsePage,
  BrowseSort,
} from '@infinite-viewer/contracts';

export interface BrowseViewSnapshot {
  readonly windowOffset: number;
  readonly windowLimit: number;
  readonly total: number;
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly selectionAnchorLocationKey: string | null;
  readonly orderedLocationKeys: ReadonlyArray<string>;
}

/** Grid view captured before a whole-library Photo session replaces the navigable total. */
export interface TemporaryLibraryPhotoSession extends BrowseViewSnapshot {
  readonly catalogRevision: number;
  readonly filter: BrowseClassificationFilter;
  readonly collectionId: string | null;
  readonly folderPrefix: string | null;
  readonly sort: BrowseSort;
}

export function browseViewFromSession(session: TemporaryLibraryPhotoSession): BrowseViewSnapshot {
  return {
    windowOffset: session.windowOffset,
    windowLimit: session.windowLimit,
    total: session.total,
    assets: session.assets,
    selectedLocationKey: session.selectedLocationKey,
    selectedLocationKeys: session.selectedLocationKeys,
    selectionAnchorLocationKey: session.selectionAnchorLocationKey,
    orderedLocationKeys: session.orderedLocationKeys,
  };
}

/**
 * Reloaded page after the catalogue changed. Selection is kept only when the key is still on
 * that page. A file that changed but remains on the page is kept via the reloaded record.
 */
export function restoredBrowseSelection(
  session: TemporaryLibraryPhotoSession,
  page: BrowsePage,
): BrowseViewSnapshot {
  const available = new Set(page.assets.map((asset) => asset.locationKey));
  const selectedLocationKeys = session.selectedLocationKeys.filter((key) => available.has(key));
  const selectedLocationKey =
    session.selectedLocationKey && available.has(session.selectedLocationKey)
      ? session.selectedLocationKey
      : (selectedLocationKeys[0] ?? page.assets[0]?.locationKey ?? null);
  const retained =
    selectedLocationKeys.length > 0 ? selectedLocationKeys : selectedLocationKey ? [selectedLocationKey] : [];
  return {
    windowOffset: page.offset,
    windowLimit: page.assets.length,
    total: page.total,
    assets: page.assets,
    selectedLocationKey,
    selectedLocationKeys: retained,
    selectionAnchorLocationKey: selectedLocationKey,
    orderedLocationKeys: page.assets.map((asset) => asset.locationKey),
  };
}
