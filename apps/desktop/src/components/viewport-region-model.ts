import type { QualityMode } from '@infinite-viewer/contracts';

export const MIN_DPI_SCALE = 0.25;
export const STANDARD_MAX_DPI_SCALE = 2;
export const ECO_MAX_DPI_SCALE = 1.5;

export function clampedDpiScale(devicePixelRatio: number, qualityMode: QualityMode): number {
  const maxScale = qualityMode === 'eco' ? ECO_MAX_DPI_SCALE : STANDARD_MAX_DPI_SCALE;
  const raw = Number.isFinite(devicePixelRatio) ? devicePixelRatio : 1;
  return Math.min(Math.max(raw, MIN_DPI_SCALE), maxScale);
}
