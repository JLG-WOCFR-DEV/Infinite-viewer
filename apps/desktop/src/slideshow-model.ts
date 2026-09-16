export const SLIDESHOW_INTERVALS_MS = [2000, 3000, 5000, 10000] as const;
export type SlideshowIntervalMs = (typeof SLIDESHOW_INTERVALS_MS)[number];
export const DEFAULT_SLIDESHOW_INTERVAL_MS: SlideshowIntervalMs = 3000;

export function parseSlideshowInterval(value: unknown): SlideshowIntervalMs {
  return SLIDESHOW_INTERVALS_MS.find((interval) => interval === value) ?? DEFAULT_SLIDESHOW_INTERVAL_MS;
}

export function slideshowIntervalLabel(intervalMs: SlideshowIntervalMs): string {
  return `${(intervalMs / 1000).toLocaleString('fr-FR')} s`;
}

export function nextSlideshowIndex(input: {
  readonly currentIndex: number | null;
  readonly total: number;
  readonly wrap: boolean;
  readonly shuffle: boolean;
  readonly random?: () => number;
}): number | null {
  if (input.total <= 0) return null;
  if (input.currentIndex === null) return 0;
  if (input.total === 1) return input.wrap ? 0 : null;
  if (input.shuffle) {
    const random = input.random ?? Math.random;
    const offset = Math.floor(random() * (input.total - 1)) + 1;
    return (input.currentIndex + offset) % input.total;
  }
  const next = input.currentIndex + 1;
  if (next < input.total) return next;
  return input.wrap ? 0 : null;
}
