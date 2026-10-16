import { expect, it, vi } from 'vitest';
import type { BoardGesturePayload, BoardGestureResult } from '@infinite-viewer/contracts';
import { createBoardGestureRunner } from './board-gesture-runner';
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
    onError: vi.fn<(retry: (() => Promise<void>) | null, cancel: () => Promise<void>) => void>(),
  };
  return { io, callbacks, runner: createBoardGestureRunner(callbacks, io) };
}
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
