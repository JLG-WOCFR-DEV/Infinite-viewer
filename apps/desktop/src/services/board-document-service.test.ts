import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import {
  applyBoardDocument,
  installBoardDocumentE2EAdapter,
  readBoardDocument,
  BoardRevisionConflict,
  leaveBoardDocument,
} from './board-document-service';
import type { BoardOperationPayload } from '@infinite-viewer/contracts';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn<typeof invoke>() }));
const id = 'd0000000-0000-4000-8000-000000000001';
const other = 'd0000000-0000-4000-8000-000000000002';
const doc = {
  boardId: id,
  name: 'Composition',
  revision: 2,
  deleted: false,
  undoCount: 1,
  redoCount: 0,
  nodeCount: 3,
};
const call = vi.fn<(command: string, args: Record<string, unknown>) => Promise<unknown>>();
beforeEach(() => {
  vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
  vi.stubGlobal('window', {});
  installBoardDocumentE2EAdapter({ invoke: call });
  call.mockReset();
  vi.mocked(invoke).mockReset();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});
it('rejects foreign document replies and impossible counters at the I/O boundary', async () => {
  call.mockResolvedValueOnce({ ...doc, boardId: other });
  await expect(readBoardDocument(id)).rejects.toThrow(/autre document/);
  call.mockResolvedValueOnce({ ...doc, nodeCount: 100_001 });
  await expect(readBoardDocument(id)).rejects.toThrow(/./);
});
it('validates the request before invoking and checks operation identity on acknowledgement', async () => {
  const payload: BoardOperationPayload = {
    boardId: id,
    expectedRevision: 1,
    operationId: id,
    command: 'Undo',
  };
  await expect(applyBoardDocument({ ...payload, expectedRevision: Infinity })).rejects.toThrow(/./);
  expect(call).not.toHaveBeenCalled();
  call.mockResolvedValueOnce({ ...doc, operationId: other, committedRevision: 2, replayed: false });
  await expect(applyBoardDocument(payload)).rejects.toThrow(/opération/);
  expect(call).toHaveBeenCalledWith('library_board_apply', { payload });
});

it('distinguishes a rejected revision from an uncertain reply', async () => {
  call.mockRejectedValueOnce('board document revision has changed');
  await expect(
    applyBoardDocument({ boardId: id, expectedRevision: 1, operationId: id, command: 'Undo' }),
  ).rejects.toBeInstanceOf(BoardRevisionConflict);
});

it('waits for native departure acknowledgement and propagates save failure', async () => {
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
  let complete: (() => void) | undefined;
  vi.mocked(invoke).mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        complete = resolve;
      }),
  );
  const leaving = leaveBoardDocument(id);
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('viewport_board_leave', { boardId: id }));
  let acknowledged = false;
  void leaving.then(() => {
    acknowledged = true;
  });
  expect(acknowledged).toBe(false);
  complete?.();
  await leaving;
  expect(acknowledged).toBe(true);
  vi.mocked(invoke).mockRejectedValueOnce('board document revision has changed');
  await expect(leaveBoardDocument(id)).rejects.toThrow(/enregistrée/);
});
