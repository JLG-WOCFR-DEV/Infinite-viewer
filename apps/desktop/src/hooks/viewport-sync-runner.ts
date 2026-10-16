import type { ViewportSyncResult } from '@infinite-viewer/contracts';

interface ViewportSyncCallbacks {
  readonly sync: () => Promise<ViewportSyncResult>;
  readonly setScene: (result: ViewportSyncResult) => Promise<ViewportSyncResult>;
  readonly onResult: (result: ViewportSyncResult) => void;
  readonly onError: (error: unknown) => void;
}

/** Owns the lifetime of asynchronous surface/scene synchronization, not camera state. */
export function createViewportSyncRunner(callbacks: ViewportSyncCallbacks) {
  let disposed = false;
  let generation = 0;
  return {
    async run(): Promise<void> {
      if (disposed) return;
      const request = ++generation;
      const isCurrent = () => !disposed && request === generation;
      try {
        const result = await callbacks.sync();
        if (!isCurrent()) return;
        const rendered = await callbacks.setScene(result);
        if (isCurrent()) callbacks.onResult(rendered);
      } catch (error: unknown) {
        if (isCurrent()) callbacks.onError(error);
      }
    },
    dispose(): void {
      disposed = true;
    },
  };
}
