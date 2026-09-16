import type { LayoutMode } from '@infinite-viewer/contracts';
import { useEffect, useEffectEvent } from 'react';

import { nextSlideshowIndex, type SlideshowIntervalMs } from '../slideshow-model';

interface UsePhotoSlideshowOptions {
  readonly playing: boolean;
  readonly layoutMode: LayoutMode;
  readonly currentIndex: number | null;
  readonly total: number;
  readonly wrap: boolean;
  readonly shuffle: boolean;
  readonly intervalMs: SlideshowIntervalMs;
  readonly onAdvanceTo: (index: number) => void;
  readonly onStop: () => void;
}

export function usePhotoSlideshow({
  playing,
  layoutMode,
  currentIndex,
  total,
  wrap,
  shuffle,
  intervalMs,
  onAdvanceTo,
  onStop,
}: UsePhotoSlideshowOptions): void {
  const tick = useEffectEvent(() => {
    const next = nextSlideshowIndex({ currentIndex, total, wrap, shuffle });
    if (next === null) {
      onStop();
      return;
    }
    onAdvanceTo(next);
  });

  useEffect(() => {
    if (!playing || layoutMode !== 'focus') {
      return () => undefined;
    }
    const timer = globalThis.setInterval(() => {
      tick();
    }, intervalMs);
    return () => {
      globalThis.clearInterval(timer);
    };
  }, [intervalMs, layoutMode, playing]);
}
