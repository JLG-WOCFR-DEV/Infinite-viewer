import { expect, it, vi, beforeEach, afterEach } from 'vitest';
import { resizeBoardSelection, readBoardSizeContext, cancelBoardSize } from './board-size-service';
import { BoardCheckpointBlocked } from './board-document-service';
const invoke = vi.hoisted(() => {
  // The workspace can load this service before this file installs its native mock.
  vi.resetModules();
  return vi.fn<(name: string, args: unknown) => Promise<unknown>>();
});
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
const id = 'd0000000-0000-4000-8000-000000000001';
const context = { boardId: id, revision: 2, scopeGeneration: 4 };
const payload = { context, interactionId: id, direction: 'grow' as const };
it('preserves the exact checkpoint owner before retrying a retained size command', async () => {
  invoke.mockRejectedValueOnce(
    JSON.stringify({ kind: 'checkpointBlocked', boardId: id, operationId: id, checkpointId: id }),
  );
  const cause = await resizeBoardSelection(payload).catch((error: unknown) => error);
  expect(cause).toBeInstanceOf(BoardCheckpointBlocked);
  expect(cause).toMatchObject({ checkpointId: id });
});
afterEach(() => vi.unstubAllGlobals());
beforeEach(() => {
  invoke.mockReset();
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
});
it('sends direction and identity only and rejects a receipt for another operation', async () => {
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
      operationId: id,
      committedRevision: 3,
      replayed: false,
    },
  });
  expect((await resizeBoardSelection(payload)).document?.revision).toBe(3);
  expect(invoke).toHaveBeenCalledWith('viewport_board_scale_selected', { payload });
  invoke.mockResolvedValueOnce({ active: false, document: null });
  await expect(resizeBoardSelection(payload)).rejects.toThrow(/reçu/);
});
it('validates scope and permits only the exact retained envelope to be cancelled', async () => {
  invoke.mockResolvedValueOnce({ ...context, revision: 3 });
  await expect(readBoardSizeContext({ boardId: id, revision: 2 })).rejects.toThrow(/portée/);
  invoke.mockResolvedValueOnce({ active: false, document: null });
  await cancelBoardSize(payload);
  expect(invoke).toHaveBeenLastCalledWith('viewport_board_gesture', {
    payload: { context, interactionId: id, action: { type: 'cancel' } },
  });
});

it('rejects selection metadata from an older revision even when the operation receipt matches', async () => {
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
      operationId: id,
      committedRevision: 3,
      replayed: false,
    },
    selection: { boardId: id, revision: 2, selectedCount: 1, activeNodeId: null },
  });
  await expect(resizeBoardSelection(payload)).rejects.toThrow(/révision/);
});
