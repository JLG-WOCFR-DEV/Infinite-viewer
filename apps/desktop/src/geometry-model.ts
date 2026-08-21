import type { BrowseAsset, NormalizedCrop } from '@infinite-viewer/contracts';

export const CROP_PRESETS: ReadonlyArray<{
  readonly label: string;
  readonly aspectRatio: number | null;
}> = [
  { label: 'Original', aspectRatio: null },
  { label: '1:1', aspectRatio: 1 },
  { label: '4:5', aspectRatio: 4 / 5 },
  { label: '3:2', aspectRatio: 3 / 2 },
  { label: '16:9', aspectRatio: 16 / 9 },
];

export interface CropDraft {
  readonly assetId: string;
  readonly aspectRatio: number | null;
  readonly lockedAspectRatio: number | null;
  readonly crop: NormalizedCrop | null;
  readonly straightenDegrees: number;
}

export function orientedSourceAspect(asset: BrowseAsset): number | null {
  if (!asset.width || !asset.height) return null;
  return asset.quarterTurns % 2 === 1 ? asset.height / asset.width : asset.width / asset.height;
}

export function effectiveCropAspect(asset: BrowseAsset): number | null {
  if (!asset.width || !asset.height || !asset.crop) return null;
  const sourceAspect = orientedSourceAspect(asset);
  if (sourceAspect === null) return null;
  return sourceAspect * (asset.crop.width / asset.crop.height);
}

export function isCropPresetActive(asset: BrowseAsset | null, aspectRatio: number | null): boolean {
  if (!asset) return false;
  if (aspectRatio === null) {
    if (asset.crop === null) return true;
    const sourceAspect = orientedSourceAspect(asset);
    const current = effectiveCropAspect(asset);
    return sourceAspect !== null && current !== null && Math.abs(current - sourceAspect) <= 0.01;
  }
  const current = effectiveCropAspect(asset);
  return current !== null && Math.abs(current - aspectRatio) <= 0.01;
}
