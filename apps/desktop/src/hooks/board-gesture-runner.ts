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
  readonly onError: (retry: (() => Promise<void>) | null, cancel: () => Promise<void>) => void;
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
  let current: Omit<BoardGesturePayload, 'action'> | null = null;
  let queued: Array<BoardGestureAction> = [];
  let sequence = 0;
  const cancelCurrent = async () => {
    const session = current;
    current = null;
    if (session) await io.apply({ ...session, action: { type: 'cancel' } }).catch(() => undefined);
  };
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
          if (action.type === 'end') callbacks.onBusy();
          const result = await io.apply(payload);
          if (disposed) {
            await cancelCurrent();
            return;
          }
          if (action.type === 'end') {
            current = null;
            callbacks.onCommit(result);
          }
          if (action.type === 'cancel') current = null;
        } catch {
          queued = [];
          if (!disposed) {
            const session = current;
            const retry =
              action.type === 'end' && session
                ? async () => {
                    callbacks.onBusy();
                    try {
                      const result = await io.apply({ ...session, action: { type: 'end' } });
                      if (!disposed) {
                        current = null;
                        callbacks.onCommit(result);
                      }
                    } catch {
                      if (!disposed) callbacks.onError(retry, cancelCurrent);
                    }
                  }
                : null;
            callbacks.onError(retry, cancelCurrent);
            if (!retry) await cancelCurrent();
          }
          return;
        }
      }
    } finally {
      running = false;
      if (disposed) await cancelCurrent();
      else if (queued.length > 0) void pump();
    }
  };
  return {
    enqueue(action: BoardGestureAction) {
      if (disposed) return;
      const last = queued.at(-1);
      if (action.type === 'update' && last?.type === 'update') queued[queued.length - 1] = action;
      else queued.push(action);
      void pump();
    },
    dispose() {
      disposed = true;
      sequence += 1;
      queued = [];
      if (!running) void cancelCurrent();
    },
  };
}
