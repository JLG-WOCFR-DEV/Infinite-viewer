import type { PhotoHistogram } from '@infinite-viewer/contracts';

export const PHOTO_HISTOGRAM_VIEW_WIDTH = 128;
export const PHOTO_HISTOGRAM_VIEW_HEIGHT = 36;

export function hasPhotoHistogram(histogram: PhotoHistogram | null | undefined): histogram is PhotoHistogram {
  if (!histogram) return false;
  const { luma, red, green, blue } = histogram;
  if (
    luma.length === 0 ||
    red.length !== luma.length ||
    green.length !== luma.length ||
    blue.length !== luma.length
  ) {
    return false;
  }
  return luma.some((value) => value > 0) || red.some((value) => value > 0);
}

export function histogramBarHeights(values: ReadonlyArray<number>, height: number): ReadonlyArray<number> {
  const peak = Math.max(0, ...values);
  if (peak <= 0 || height <= 0) return values.map(() => 0);
  return values.map((value) => (value <= 0 ? 0 : Math.max(1, Math.round((value / peak) * height))));
}

export function histogramPolyline(values: ReadonlyArray<number>, width: number, height: number): string {
  const bars = histogramBarHeights(values, height);
  if (bars.length === 0) return '';
  const step = bars.length === 1 ? 0 : width / (bars.length - 1);
  return bars
    .map((bar, index) => {
      const command = index === 0 ? 'M' : 'L';
      return `${command}${(index * step).toFixed(2)},${(height - bar).toFixed(2)}`;
    })
    .join(' ');
}
