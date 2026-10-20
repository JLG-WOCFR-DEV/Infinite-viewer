import { beforeEach, expect, it, vi } from 'vitest';
import type { BoardGesturePayload } from '@infinite-viewer/contracts';
const invoke = vi.hoisted(() => {
  // Shared workspace tests can load the service before its native mock is installed.
  vi.resetModules();
  return vi.fn<(name: string, args: unknown) => Promise<unknown>>();
});
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
import { applyBoardGesture, readBoardGestureContext } from './board-gesture-service';
import { BoardCheckpointBlocked } from './board-document-service';
const id = 'd0000000-0000-4000-8000-000000000001';
const context = { boardId: id, revision: 2, scopeGeneration: 4 };
it('preserves the checkpoint owner through the native string error and Effect boundary', async () => {
  invoke.mockRejectedValueOnce(
    JSON.stringify({ kind: 'checkpointBlocked', boardId: id, operationId: id, checkpointId: id }),
  );
  const cause = await applyBoardGesture({ context, interactionId: id, action: { type: 'end' } }).catch(
    (error: unknown) => error,
  );
  expect(cause).toBeInstanceOf(BoardCheckpointBlocked);
  expect(cause).toMatchObject({ checkpointId: id });
});
it('accepts a read-only marquee answer only for the exact requested document revision', async () => {
  const selection = { boardId: id, revision: 2, selectedCount: 1500, activeNodeId: null };
  invoke.mockResolvedValueOnce({ active: false, document: null, selection });
  await expect(applyBoardGesture({ context, interactionId: id, action: { type: 'end' } })).resolves.toEqual({
    active: false,
    document: null,
    selection,
  });
});
it.each([
  { boardId: id, revision: 3 },
  { boardId: 'd0000000-0000-4000-8000-000000000002', revision: 2 },
])('rejects a read-only answer from another scope: %j', async (invalid) => {
  invoke.mockResolvedValueOnce({
    active: false,
    document: null,
    selection: { ...invalid, selectedCount: 1500, activeNodeId: null },
  });
  await expect(applyBoardGesture({ context, interactionId: id, action: { type: 'end' } })).rejects.toThrow(
    /révision/,
  );
});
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
