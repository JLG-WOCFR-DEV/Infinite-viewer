import { expect, it, vi } from 'vitest';
import type { BoardGesturePayload, BoardGestureResult } from '@infinite-viewer/contracts';
import { createBoardGestureRunner } from './board-gesture-runner';
import { BoardCheckpointBlocked } from '../services/board-document-service';
import { BoardDocumentWorkspace } from '../board-document-workspace';
const id = 'd0000000-0000-4000-8000-000000000001';
const context = { boardId: id, revision: 2, scopeGeneration: 4 };
const success: BoardGestureResult = { active: false, document: null };
function fixture() {
  const io = {
    scope: vi.fn<() => Promise<typeof context>>(async () => context),
    apply: vi.fn<(p: BoardGesturePayload) => Promise<BoardGestureResult>>(async () => success),
    uuid: () => id,
  };
  const callbacks = {
    context: { boardId: id, revision: 2 },
    onCommit: vi.fn<(result: BoardGestureResult) => void>(),
    onBusy: vi.fn<() => void>(),
    onBegin: vi.fn<() => ReturnType<typeof vi.fn<() => void>>>(() => vi.fn<() => void>()),
    onError:
      vi.fn<(retry: (() => Promise<void>) | null, cancel: () => Promise<void>, cause?: unknown) => void>(),
  };
  return { io, callbacks, runner: createBoardGestureRunner(callbacks, io) };
}
it('forwards the structured checkpoint dependency on both first end and its exact retry', async () => {
  const f = fixture();
  const failure = new BoardCheckpointBlocked(id);
  f.io.apply.mockImplementation(async (payload) => {
    if (payload.action.type === 'end') throw failure;
    return success;
  });
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  f.runner.enqueue({ type: 'end' });
  await vi.waitFor(() => expect(f.callbacks.onError).toHaveBeenCalledOnce());
  expect(f.callbacks.onError.mock.calls[0]![2]).toBe(failure);
  await f.callbacks.onError.mock.calls[0]![0]?.();
  expect(f.callbacks.onError.mock.calls[1]![2]).toBe(failure);
  expect(f.io.apply.mock.calls.at(-1)![0]).toEqual(f.io.apply.mock.calls[1]![0]);
});

it.each([false, true])(
  'keeps the semantic retry after Refresh retires its pointer runner (second blockage: %s)',
  async (secondBlockage) => {
    const doc = {
      boardId: id,
      name: 'Retained gesture',
      revision: 2,
      deleted: false,
      nodeCount: 1,
      undoCount: 0,
      redoCount: 0,
    };
    const secondOwner = 'd0000000-0000-4000-8000-000000000002';
    let resumed: string | null = null;
    const retryCheckpoint = vi.fn<(owner: string) => Promise<null>>(async (owner) => {
      resumed = owner;
      return null;
    });
    const workspace = new BoardDocumentWorkspace({
      list: async () => ({ documents: [doc], nextAfterId: null }),
      read: async () => ({ ...doc }),
      apply: async (payload) => ({
        ...doc,
        operationId: payload.operationId,
        committedRevision: 2,
        replayed: false,
      }),
      uuid: () => id,
      retryCheckpoint,
    });
    await workspace.open(id);
    const apply = vi.fn<(payload: BoardGesturePayload) => Promise<BoardGestureResult>>(async (payload) => {
      if (payload.action.type === 'cancel')
        throw new Error('Retry the pending document gesture before cancelling');
      if (payload.action.type === 'end') {
        if (!resumed) throw new BoardCheckpointBlocked(id);
        if (secondBlockage && resumed === id) throw new BoardCheckpointBlocked(secondOwner);
        return {
          active: false,
          document: { ...doc, revision: 3, operationId: id, committedRevision: 3, replayed: false },
        };
      }
      return success;
    });
    const runner = createBoardGestureRunner(
      {
        context,
        onBusy: workspace.gestureBusy,
        onCommit: workspace.gestureResult,
        onError: workspace.gestureError,
      },
      { scope: async () => context, apply, uuid: () => id },
    );
    runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
    runner.enqueue({ type: 'end' });
    await vi.waitFor(() => expect(workspace.getSnapshot().retryable).toBe(true));
    const original = apply.mock.calls.at(-1)![0];
    await workspace.refresh();
    expect(apply.mock.calls.at(-1)![0].action.type).toBe('cancel');
    expect(workspace.getSnapshot()).toMatchObject({ retryable: true, busy: false });
    runner.dispose(); // Refresh gives App a fresh document object and replaces its input effect.
    await workspace.retry();
    expect(retryCheckpoint).toHaveBeenCalledExactlyOnceWith(id);
    expect(workspace.getSnapshot().retryable).toBe(secondBlockage);
    if (secondBlockage) {
      await workspace.retry();
    }
    expect(retryCheckpoint.mock.calls).toEqual(secondBlockage ? [[id], [secondOwner]] : [[id]]);
    expect(apply.mock.calls.at(-1)![0]).toEqual(original);
    expect(workspace.getSnapshot()).toMatchObject({ retryable: false, active: { revision: 3 } });
    runner.dispose();
  },
);

it('does not accept a new Begin or allocate another identity while End belongs to the workspace', async () => {
  const f = fixture();
  f.io.apply.mockImplementation(async (payload) => {
    if (payload.action.type === 'end') throw new BoardCheckpointBlocked(id);
    return success;
  });
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  f.runner.enqueue({ type: 'end' });
  await vi.waitFor(() => expect(f.callbacks.onError).toHaveBeenCalledOnce());
  const release = f.callbacks.onBegin.mock.results[0]!.value;
  expect(release).not.toHaveBeenCalled();
  f.runner.enqueue({ type: 'begin', x: 100, y: 100, pan: false });
  expect(f.io.scope).toHaveBeenCalledOnce();
  expect(f.callbacks.onError).toHaveBeenCalledOnce();
  f.io.apply.mockResolvedValue(success);
  await f.callbacks.onError.mock.calls[0]![0]?.();
  expect(f.io.apply.mock.calls.at(-1)![0].interactionId).toBe(id);
  expect(f.callbacks.onCommit).toHaveBeenCalledOnce();
  expect(release).toHaveBeenCalledOnce();
});

it.each([false, true])(
  'delivers an accepted End after its pointer effect is disposed (failed reply: %s)',
  async (failedReply) => {
    const f = fixture();
    const result = Promise.withResolvers<BoardGestureResult>();
    f.io.apply.mockImplementation(async (payload) =>
      payload.action.type === 'end' ? result.promise : success,
    );
    f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
    f.runner.enqueue({ type: 'end' });
    await vi.waitFor(() => expect(f.callbacks.onBusy).toHaveBeenCalledOnce());
    f.runner.dispose();
    if (failedReply) result.reject(new BoardCheckpointBlocked(id));
    else result.resolve(success);
    await vi.waitFor(() =>
      expect(f.callbacks.onError.mock.calls.length + f.callbacks.onCommit.mock.calls.length).toBe(1),
    );
    expect(f.callbacks.onError.mock.calls[0]?.[2] instanceof BoardCheckpointBlocked).toBe(failedReply);
    if (failedReply) {
      f.io.apply.mockResolvedValue(success);
      await f.callbacks.onError.mock.calls[0]![0]?.();
    }
    await vi.waitFor(() => expect(f.callbacks.onCommit).toHaveBeenCalledOnce());
    expect(f.io.apply.mock.calls.map(([payload]) => payload.action.type)).not.toContain('cancel');
  },
);
it('preserves begin/update/end order while coalescing moves during a pending scope read', async () => {
  const f = fixture();
  const scope = Promise.withResolvers<typeof context>();
  f.io.scope.mockReturnValueOnce(scope.promise);
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  f.runner.enqueue({ type: 'update', x: 40, y: 30, dtMs: 10 });
  f.runner.enqueue({ type: 'update', x: 70, y: 50, dtMs: 10 });
  f.runner.enqueue({ type: 'end' });
  expect(f.io.apply).not.toHaveBeenCalled();
  scope.resolve(context);
  await vi.waitFor(() => expect(f.callbacks.onCommit).toHaveBeenCalledOnce());
  expect(f.io.apply.mock.calls.map(([p]) => p.action.type)).toEqual(['begin', 'update', 'end']);
  expect(f.io.apply.mock.calls[1]![0].action).toEqual({ type: 'update', x: 70, y: 50, dtMs: 10 });
  expect(new Set(f.io.apply.mock.calls.map(([p]) => p.interactionId)).size).toBe(1);
});
it('never starts a stale gesture after disposal during scope loading', async () => {
  const f = fixture();
  const scope = Promise.withResolvers<typeof context>();
  f.io.scope.mockReturnValueOnce(scope.promise);
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  f.runner.dispose();
  scope.resolve(context);
  await Promise.resolve();
  await Promise.resolve();
  expect(f.io.apply).not.toHaveBeenCalled();
  expect(f.callbacks.onCommit).not.toHaveBeenCalled();
  expect(f.callbacks.onBegin.mock.results[0]!.value).toHaveBeenCalledOnce();
});

it('releases a scope failure and never releases an uncertain End on disposal', async () => {
  const scopeFailure = fixture();
  scopeFailure.io.scope.mockRejectedValue(new Error('scope unavailable'));
  scopeFailure.runner.enqueue({ type: 'begin', x: 10, y: 10, pan: false });
  await vi.waitFor(() => expect(scopeFailure.callbacks.onError).toHaveBeenCalledOnce());
  expect(scopeFailure.callbacks.onBegin.mock.results[0]!.value).toHaveBeenCalledOnce();
  const f = fixture();
  f.io.apply.mockImplementation(async (payload) => {
    if (payload.action.type === 'end') throw new Error('lost End reply');
    return success;
  });
  f.runner.enqueue({ type: 'begin', x: 10, y: 10, pan: false });
  f.runner.enqueue({ type: 'end' });
  await vi.waitFor(() => expect(f.callbacks.onError).toHaveBeenCalledOnce());
  const release = f.callbacks.onBegin.mock.results[0]!.value;
  f.runner.dispose();
  expect(release).not.toHaveBeenCalled();
  f.io.apply.mockResolvedValue(success);
  await f.callbacks.onError.mock.calls[0]![0]?.();
  expect(release).toHaveBeenCalledOnce();
  expect(f.callbacks.onCommit).toHaveBeenCalledBefore(release);
});
it('retries the identical semantic end after a lost reply and does not replay pointer motion', async () => {
  const f = fixture();
  f.io.apply.mockImplementation(async (p) => {
    if (p.action.type === 'end') throw new Error('Lost reply');
    return success;
  });
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  f.runner.enqueue({ type: 'end' });
  await vi.waitFor(() => expect(f.callbacks.onError).toHaveBeenCalledOnce());
  const retry = f.callbacks.onError.mock.calls[0]![0];
  if (!retry) throw new Error('Missing semantic retry');
  const first = f.io.apply.mock.calls.at(-1)![0];
  f.io.apply.mockResolvedValue(success);
  await retry();
  expect(f.io.apply.mock.calls.at(-1)![0]).toEqual(first);
  expect(f.callbacks.onCommit).toHaveBeenCalledOnce();
});
it('cancels an accepted begin when the component disappears while its reply is pending', async () => {
  const f = fixture();
  const accepted = Promise.withResolvers<BoardGestureResult>();
  f.io.apply.mockReturnValueOnce(accepted.promise);
  f.runner.enqueue({ type: 'begin', x: 20, y: 20, pan: false });
  await vi.waitFor(() => expect(f.io.apply).toHaveBeenCalledOnce());
  f.runner.dispose();
  accepted.resolve(success);
  await vi.waitFor(() => expect(f.io.apply.mock.calls.at(-1)![0].action.type).toBe('cancel'));
  expect(f.callbacks.onCommit).not.toHaveBeenCalled();
});
