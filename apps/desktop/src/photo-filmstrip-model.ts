export const PHOTO_FILMSTRIP_RADIUS = 8;
export const PHOTO_FILMSTRIP_HEIGHT_PX = 56;

export interface PhotoFilmstripSource {
  readonly locationKey: string;
  readonly fileName: string;
  readonly layoutIndex: number;
}

export interface PhotoFilmstripItem extends PhotoFilmstripSource {
  readonly selected: boolean;
}

export function buildPhotoFilmstrip(
  assets: ReadonlyArray<PhotoFilmstripSource>,
  selectedLayoutIndex: number | null,
  radius = PHOTO_FILMSTRIP_RADIUS,
): ReadonlyArray<PhotoFilmstripItem> {
  if (selectedLayoutIndex === null || radius < 0) return [];
  const minimum = selectedLayoutIndex - radius;
  const maximum = selectedLayoutIndex + radius;
  return assets
    .filter((asset) => asset.layoutIndex >= minimum && asset.layoutIndex <= maximum)
    .toSorted((left, right) => left.layoutIndex - right.layoutIndex)
    .map((asset) => ({
      locationKey: asset.locationKey,
      fileName: asset.fileName,
      layoutIndex: asset.layoutIndex,
      selected: asset.layoutIndex === selectedLayoutIndex,
    }));
}
