import type { GridDirection, ViewportGridNavigateResult } from '@infinite-viewer/contracts';

export interface GridNavigationQueueRequest {
  readonly direction: GridDirection;
  readonly selectedLocationKey: string | null;
  readonly navigateNative: (payload: {
    readonly direction: GridDirection;
    readonly currentItemId: string | null;
  }) => Promise<ViewportGridNavigateResult | null>;
  readonly onResult: (result: ViewportGridNavigateResult) => void;
  readonly onFallback: () => void;
  readonly onError: (error: unknown) => void;
}

export interface GridNavigationQueue {
  readonly reset: (itemId: string | null) => void;
  readonly enqueue: (request: GridNavigationQueueRequest) => void;
  readonly idle: () => Promise<void>;
}

export function createGridNavigationQueue(): GridNavigationQueue {
  let chain: Promise<void> = Promise.resolve();
  let pendingItemId: string | null = null;
  let generation = 0;

  return {
    reset(itemId) {
      generation += 1;
      pendingItemId = itemId;
    },
    enqueue(request) {
      const gen = generation;
      chain = chain
        .then(async () => {
          if (gen !== generation) return;
          const currentItemId = pendingItemId ?? request.selectedLocationKey;
          const result = await request.navigateNative({
            direction: request.direction,
            currentItemId,
          });
          if (gen !== generation) return;
          if (result) {
            pendingItemId = result.itemId;
            request.onResult(result);
            return;
          }
          request.onFallback();
        })
        .catch((error: unknown) => {
          if (gen === generation) request.onError(error);
        });
    },
    idle() {
      return chain;
    },
  };
}
