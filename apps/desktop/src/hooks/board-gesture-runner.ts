import type {
  BoardGestureAction,
  BoardGesturePayload,
  BoardGestureResult,
  ViewportBoardContext,
} from '@infinite-viewer/contracts';
import { applyBoardGesture, readBoardGestureContext } from '../services/board-gesture-service';
interface Callbacks {
  readonly context: ViewportBoardContext;
  readonly onCommit: (result: BoardGestureResult) => void;
  readonly onBusy: () => void;
  readonly onError: (
    retry: (() => Promise<void>) | null,
    cancel: () => Promise<void>,
    cause?: unknown,
  ) => void;
}
interface GestureIO {
  readonly scope: typeof readBoardGestureContext;
  readonly apply: typeof applyBoardGesture;
  readonly uuid: () => string;
}
/** Pointer transport/session lifetime only. No world positions, picking or motion live here. */
export function createBoardGestureRunner(
  callbacks: Callbacks,
  io: GestureIO = {
    scope: readBoardGestureContext,
    apply: applyBoardGesture,
    uuid: () => crypto.randomUUID(),
  },
) {
  let disposed = false;
  let running = false;
  let semanticEndOwned = false;
  let current: Omit<BoardGesturePayload, 'action'> | null = null;
  let queued: Array<BoardGestureAction> = [];
  let sequence = 0;
  const cancelCurrent = async () => {
    const session = current;
    if (session) {
      await io.apply({ ...session, action: { type: 'cancel' } });
      if (current === session) {
        current = null;
        semanticEndOwned = false;
      }
    }
  };
  // End belongs to the workspace until resolution, even if its pointer effect is replaced.
  const cleanupCurrent = () =>
    semanticEndOwned ? Promise.resolve() : cancelCurrent().catch(() => undefined);
  const pump = async () => {
    if (running || disposed) return;
    running = true;
    try {
      if (queued.length > 0 && !disposed) {
        const action = queued.shift()!;
        try {
          if (action.type === 'begin') {
            const request = ++sequence;
            const context = await io.scope(callbacks.context);
            if (disposed || request !== sequence) return;
            current = { context, interactionId: io.uuid() };
          }
          const session = current;
          if (!session) return;
          const payload = { ...session, action };
          if (action.type === 'end') {
            semanticEndOwned = true;
            callbacks.onBusy();
          }
          const result = await io.apply(payload);
          if (disposed && action.type !== 'end') {
            await cleanupCurrent();
            return;
          }
          if (action.type === 'end') {
            current = null;
            semanticEndOwned = false;
            callbacks.onCommit(result);
          }
          if (action.type === 'cancel') current = null;
        } catch (cause) {
          queued = [];
          if (!disposed || action.type === 'end') {
            const session = current;
            const retry =
              action.type === 'end' && session
                ? async () => {
                    callbacks.onBusy();
                    try {
                      const result = await io.apply({ ...session, action: { type: 'end' } });
                      current = null;
                      semanticEndOwned = false;
                      callbacks.onCommit(result);
                    } catch (retryCause) {
                      callbacks.onError(retry, cancelCurrent, retryCause);
                    }
                  }
                : null;
            callbacks.onError(retry, cancelCurrent, cause);
            if (!retry) await cleanupCurrent();
          }
          return;
        }
      }
    } finally {
      running = false;
      if (disposed) await cleanupCurrent();
      else if (queued.length > 0) void pump();
    }
  };
  return {
    enqueue(action: BoardGestureAction) {
      if (disposed || semanticEndOwned) return;
      const last = queued.at(-1);
      if (action.type === 'update' && last?.type === 'update') queued[queued.length - 1] = action;
      else queued.push(action);
      void pump();
    },
    dispose() {
      disposed = true;
      sequence += 1;
      queued = [];
      if (!running) void cleanupCurrent();
    },
  };
}
