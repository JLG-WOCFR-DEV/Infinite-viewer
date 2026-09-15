import { useEffect, useState } from 'react';

import { readDisplayedPreview } from '../services/viewport-service';

/**
 * Polling cadence for the Photo zoom chip. The camera lives in Rust and animates without
 * JavaScript, so the chrome samples the displayed scale instead of mirroring every frame.
 */
export const FOCUS_ZOOM_POLL_MS = 120;

/** Rounds a displayed scale for the chip: whole percents, one decimal below 10 %. */
export function formatZoomPercent(percent: number): string {
  if (!Number.isFinite(percent) || percent <= 0) return '';
  const rounded = percent < 10 ? Math.round(percent * 10) / 10 : Math.round(percent);
  return `${rounded.toLocaleString('fr-FR', { maximumFractionDigits: 1 })} %`;
}

/** Current Photo scale in percent (100 = one source pixel per physical pixel), null when unknown. */
export function useFocusZoomPercent(enabled: boolean): number | null {
  const [percent, setPercent] = useState<number | null>(null);

  useEffect(() => {
    if (!enabled || typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) {
      return undefined;
    }
    let disposed = false;
    let polling = false;
    // The first sample of a new Photo session replaces whatever the previous session left behind.
    let fresh = true;

    const poll = async () => {
      if (polling || disposed) return;
      polling = true;
      try {
        const snapshot = await readDisplayedPreview();
        if (disposed) return;
        const next = snapshot.zoomPercent ?? null;
        const replaceAll = fresh;
        fresh = false;
        setPercent((previous) =>
          !replaceAll &&
          previous !== null &&
          next !== null &&
          formatZoomPercent(previous) === formatZoomPercent(next)
            ? previous
            : next,
        );
      } catch (error: unknown) {
        console.error('Focus zoom polling failed', error);
      } finally {
        polling = false;
      }
    };

    void poll();
    const interval = window.setInterval(() => void poll(), FOCUS_ZOOM_POLL_MS);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [enabled]);

  return enabled ? percent : null;
}
