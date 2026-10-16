import type {
  NormalizedCrop,
  ViewportCatalogContext,
  ViewportBoardContext,
  ViewportScenePayload,
  ViewportSourceQueryContext,
} from '@infinite-viewer/contracts';
import { browseItemId, type BrowseDisplayAsset } from './browse-display-asset';
import { isVectorMediaType } from './hooks/preview-scheduling';

export interface ViewportCropPreview {
  readonly assetId: string;
  readonly crop: NormalizedCrop | null;
  readonly straightenDegrees: number;
  readonly lockedAspectRatio: number | null;
}

interface ViewportSceneOptions {
  readonly boardContext?: ViewportBoardContext | null;
  readonly catalogContext: ViewportCatalogContext | null;
  readonly sourceQueryContext?: ViewportSourceQueryContext | null;
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
  readonly selectedItemIds: ReadonlyArray<string>;
  readonly activeItemId: string | null;
  readonly cropPreview: ViewportCropPreview | null;
  readonly totalAssets: number;
  readonly windowOffset: number;
  readonly windowLimit: number;
}

/** Scene metadata only. Camera, layout, picking and animation remain native. */
export function buildViewportScene({
  catalogContext,
  boardContext = null,
  sourceQueryContext = null,
  assets,
  selectedItemIds,
  activeItemId,
  cropPreview,
  totalAssets,
  windowOffset,
  windowLimit,
}: ViewportSceneOptions): ViewportScenePayload {
  if ([catalogContext, sourceQueryContext, boardContext].filter(Boolean).length > 1)
    throw new Error('Une scène doit avoir une seule portée.');
  if (boardContext)
    return {
      catalogContext: null,
      sourceQueryContext: null,
      boardContext,
      assets: [],
      totalAssets,
      windowOffset: 0,
      windowLimit,
    };
  const selected = new Set(selectedItemIds);
  return {
    catalogContext,
    sourceQueryContext,
    totalAssets,
    windowOffset,
    windowLimit,
    assets: assets.map((asset) => {
      const itemId = browseItemId(asset);
      if (asset.displayItemId && !sourceQueryContext) {
        throw new Error('Une image de regroupement nécessite sa portée native.');
      }
      const cropEditing = cropPreview?.assetId === asset.assetId;
      const crop = cropEditing ? cropPreview.crop : asset.crop;
      const straightenDegrees = cropEditing ? cropPreview.straightenDegrees : asset.straightenDegrees;
      return {
        itemId,
        assetId: asset.assetId,
        ...(sourceQueryContext ? { resource: { rootId: asset.rootId, locationKey: asset.locationKey } } : {}),
        layoutIndex: asset.layoutIndex,
        aspectRatio: asset.width && asset.height ? asset.width / asset.height : 4 / 3,
        quarterTurns: asset.quarterTurns,
        straightenDegrees,
        cropRect: crop ? ([crop.x, crop.y, crop.width, crop.height] as const) : ([0, 0, 1, 1] as const),
        cropEditing,
        cropAspectRatio: cropEditing ? cropPreview.lockedAspectRatio : null,
        canvasRect: asset.canvasRect,
        selected: selected.has(itemId),
        active: itemId === activeItemId,
        accessibilityLabel: asset.fileName,
        sourceWidth: asset.width ?? undefined,
        sourceHeight: asset.height ?? undefined,
        vector: isVectorMediaType(asset.mediaType),
      };
    }),
  };
}
