import { beforeEach, expect, it, vi } from 'vitest';
import type { BoardGesturePayload } from '@infinite-viewer/contracts';
const invoke = vi.hoisted(() => vi.fn<(name: string, args: unknown) => Promise<unknown>>());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
import { applyBoardGesture, readBoardGestureContext } from './board-gesture-service';
const id = 'd0000000-0000-4000-8000-000000000001';
const context = { boardId: id, revision: 2, scopeGeneration: 4 };
beforeEach(() => invoke.mockReset());
it('rejects invalid motion before I/O and checks the native scope identity', async () => {
  const payload: BoardGesturePayload = {
    context,
    interactionId: id,
    action: { type: 'update', x: Infinity, y: 0, dtMs: 16 },
  };
  await expect(applyBoardGesture(payload)).rejects.toThrow(/finite/);
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce({ ...context, revision: 3 });
  await expect(readBoardGestureContext({ boardId: id, revision: 2 })).rejects.toThrow(/portée/);
});
it('checks semantic receipt identity without accepting geometry or camera as UI state', async () => {
  invoke.mockResolvedValueOnce({
    active: false,
    document: {
      boardId: id,
      name: 'Synthetic',
      revision: 3,
      deleted: false,
      nodeCount: 1,
      undoCount: 1,
      redoCount: 0,
      operationId: 'd0000000-0000-4000-8000-000000000002',
      committedRevision: 3,
      replayed: false,
    },
  });
  await expect(applyBoardGesture({ context, interactionId: id, action: { type: 'end' } })).rejects.toThrow(
    /reçu/,
  );
  invoke.mockResolvedValueOnce({ active: false, document: null });
  expect(await applyBoardGesture({ context, interactionId: id, action: { type: 'cancel' } })).toEqual({
    active: false,
    document: null,
  });
});
