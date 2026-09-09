import { useEffect } from 'react';

import { mergeDisplayedPreviewProbe } from '../diagnostics/displayed-preview';
import { readDisplayedPreview } from '../services/viewport-service';
import { useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';

const DISPLAYED_PREVIEW_POLL_MS = 250;

export function useDisplayedPreviewDiagnostics(enabled: boolean): void {
  useEffect(() => {
    if (!enabled) return undefined;
    if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) {
      return undefined;
    }
    let disposed = false;

    const poll = async () => {
      try {
        const snapshot = await readDisplayedPreview();
        if (disposed) return;
        const current = useDiagnosticLogStore.getState().probe;
        if (!current) return;
        useDiagnosticLogStore.getState().setProbe({
          ...current,
          displayed: mergeDisplayedPreviewProbe(current.displayed, snapshot),
        });
      } catch (error: unknown) {
        console.error('Displayed preview diagnostic polling failed', error);
      }
    };

    void poll();
    const interval = window.setInterval(() => void poll(), DISPLAYED_PREVIEW_POLL_MS);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [enabled]);
}
