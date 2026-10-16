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

/** Visible word when the scale is exact but the texture is still a reduced preview. */
export const PHOTO_PREVIEW_QUALITY_LABEL = 'aperçu';

/** Hover explanation: the percentage stays the scale, this word is the texture. */
export const PHOTO_PREVIEW_QUALITY_HINT =
  'La texture affichée est plus petite que les pixels source. Le pourcentage reste l’échelle.';

export function formatPhotoQualityLabel(previewLimited: boolean): string {
  return previewLimited ? PHOTO_PREVIEW_QUALITY_LABEL : '';
}

export function formatPhotoZoomAria(zoomLabel: string, previewLimited: boolean): string {
  if (zoomLabel === '') return '';
  return previewLimited ? `Zoom ${zoomLabel}, ${PHOTO_PREVIEW_QUALITY_LABEL}` : `Zoom ${zoomLabel}`;
}

export interface FocusZoomReadout {
  readonly percent: number | null;
  readonly previewLimited: boolean;
}

const HIDDEN_ZOOM: FocusZoomReadout = { percent: null, previewLimited: false };

/** Current Photo scale, plus whether that scale is still showing a reduced texture. */
export function useFocusZoomPercent(enabled: boolean): FocusZoomReadout {
  const [readout, setReadout] = useState<FocusZoomReadout>(HIDDEN_ZOOM);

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
        const next: FocusZoomReadout = {
          percent: snapshot.zoomPercent ?? null,
          previewLimited: snapshot.previewLimited,
        };
        const replaceAll = fresh;
        fresh = false;
        setReadout((previous) => {
          if (
            replaceAll ||
            previous.previewLimited !== next.previewLimited ||
            previous.percent === null ||
            next.percent === null ||
            formatZoomPercent(previous.percent) !== formatZoomPercent(next.percent)
          ) {
            return next;
          }
          return previous;
        });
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

  return enabled ? readout : HIDDEN_ZOOM;
}
