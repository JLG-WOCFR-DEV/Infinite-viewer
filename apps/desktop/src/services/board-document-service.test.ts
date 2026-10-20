import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import {
  applyBoardDocument,
  installBoardDocumentE2EAdapter,
  readBoardDocument,
  BoardRevisionConflict,
  BoardCommandRejected,
  BoardCheckpointBlocked,
  retryBoardCheckpoint,
  leaveBoardDocument,
  readBoardNote,
  readBoardNotePlacement,
} from './board-document-service';
import type { BoardOperationPayload } from '@infinite-viewer/contracts';
// This file replaces imports that other unit tests can already have loaded.
vi.hoisted(() => vi.resetModules());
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

it('binds a pre-execution checkpoint blockage to the original operation and owner', async () => {
  const payload = { boardId: id, operationId: id, expectedRevision: 1, command: 'Undo' } as const;
  const failure = { kind: 'checkpointBlocked', boardId: id, operationId: id, checkpointId: other };
  call.mockRejectedValueOnce(failure);
  await expect(applyBoardDocument(payload)).rejects.toMatchObject({ checkpointId: other });
  call.mockResolvedValueOnce(null);
  await retryBoardCheckpoint(other);
  expect(call).toHaveBeenLastCalledWith('viewport_board_checkpoint_retry', { checkpointId: other });
});

it.each([
  { kind: 'checkpointBlocked', boardId: other, operationId: id, checkpointId: other },
  { kind: 'checkpointBlocked', boardId: id, operationId: other, checkpointId: other },
  { kind: 'checkpointBlocked', boardId: id, operationId: id, checkpointId: 'not-an-identity' },
  {
    kind: 'checkpointBlocked',
    boardId: id,
    operationId: id,
    checkpointId: '00000000-0000-0000-0000-000000000000',
  },
  'checkpointBlocked',
])('never trusts a checkpoint dependency without matching operation identity: %o', async (failure) => {
  call.mockRejectedValueOnce(failure);
  const cause = await applyBoardDocument({
    boardId: id,
    operationId: id,
    expectedRevision: 1,
    command: 'Undo',
  }).catch((error: unknown) => error);
  expect(cause).not.toBeInstanceOf(BoardCheckpointBlocked);
  expect(cause).not.toBeInstanceOf(BoardCommandRejected);
});

it('keeps prior uncertainty outside the immutable command and never decodes a later refusal as proof', async () => {
  const payload = { boardId: id, operationId: id, expectedRevision: 1, command: 'Undo' } as const;
  call.mockRejectedValueOnce({ kind: 'rejected', boardId: id, operationId: id, reason: 'revision' });
  const cause = await applyBoardDocument(payload, true).catch((error: unknown) => error);
  expect(cause).not.toBeInstanceOf(BoardCommandRejected);
  expect(call).toHaveBeenLastCalledWith('library_board_apply', { payload, priorOutcomeUncertain: true });
  const invalid = await applyBoardDocument({ ...payload, expectedRevision: Infinity }, true).catch(
    (error: unknown) => error,
  );
  expect(invalid).not.toBeInstanceOf(BoardCommandRejected);
  expect(call).toHaveBeenCalledOnce();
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
it('binds note replies to the exact document, node and revision and rejects invalid text', async () => {
  const request = { boardId: id, revision: 2, nodeId: other };
  const note = { ...request, text: '  Été\n中文  ' };
  call.mockResolvedValueOnce(note);
  expect(await readBoardNote(request)).toEqual(note);
  expect(call).toHaveBeenCalledWith('library_board_note_read', request);
  call.mockResolvedValueOnce({ ...note, nodeId: id });
  await expect(readBoardNote(request)).rejects.toThrow(/changé/);
  call.mockResolvedValueOnce({ ...note, boardId: other });
  await expect(readBoardNote(request)).rejects.toThrow(/changé/);
  call.mockResolvedValueOnce({ ...note, revision: 3 });
  await expect(readBoardNote(request)).rejects.toThrow(/changé/);
  call.mockResolvedValueOnce({ ...note, text: '\u0000' });
  await expect(readBoardNote(request)).rejects.toThrow(/invalide/);
  call.mockResolvedValueOnce({ ...note, text: null });
  expect((await readBoardNote(request)).text).toBeNull();
});
it('accepts only a finite placement captured for the requested document revision', async () => {
  const context = { boardId: id, revision: 2 };
  const placement = {
    ...context,
    transform: { rect: { x: -160, y: -110, width: 320, height: 220 }, rotation_degrees: 0, crop: null },
  };
  call.mockResolvedValueOnce(placement);
  expect(await readBoardNotePlacement(context)).toEqual(placement);
  expect(call).toHaveBeenCalledWith('viewport_board_note_placement', { boardContext: context });
  call.mockResolvedValueOnce({ ...placement, revision: 1 });
  await expect(readBoardNotePlacement(context)).rejects.toThrow(/vue a changé/);
  call.mockResolvedValueOnce({
    ...placement,
    transform: { ...placement.transform, rect: { ...placement.transform.rect, x: NaN } },
  });
  await expect(readBoardNotePlacement(context)).rejects.toThrow(/invalide/);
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

it('validates note bytes before transport and preserves the revision and native mutation tag', async () => {
  const payload: BoardOperationPayload = {
    boardId: id,
    expectedRevision: 1,
    operationId: other,
    command: { EditNodes: { mutations: [{ SetNote: { id, text: '🙂'.repeat(2_049) } }] } },
  };
  await expect(applyBoardDocument(payload)).rejects.toMatchObject({ reason: 'invalidRequest' });
  expect(call).not.toHaveBeenCalled();
  const command = { EditNodes: { mutations: [{ SetNote: { id, text: '  中文\n  ' } }] } } as const;
  call.mockResolvedValueOnce({ ...doc, operationId: other, committedRevision: 2, replayed: false });
  await applyBoardDocument({ ...payload, command });
  expect(call).toHaveBeenCalledWith('library_board_apply', { payload: { ...payload, command } });
});

it('distinguishes a rejected revision from an uncertain reply', async () => {
  call.mockRejectedValueOnce({ kind: 'rejected', boardId: id, operationId: id, reason: 'revision' });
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

it('accepts only identity-bound native rejections and keeps malformed or post-commit errors uncertain', async () => {
  const payload: BoardOperationPayload = {
    boardId: id,
    expectedRevision: 1,
    operationId: id,
    command: 'Undo',
  };
  call.mockRejectedValueOnce({ kind: 'rejected', boardId: id, operationId: id, reason: 'capacity' });
  await expect(applyBoardDocument(payload)).rejects.toMatchObject({
    reason: 'capacity',
    message: expect.stringContaining('masqués par l’historique'),
  });
  call.mockResolvedValueOnce({
    ...doc,
    operationId: id,
    committedRevision: 2,
    replayed: false,
    nodeCount: -1,
  });
  const malformed = await applyBoardDocument(payload).catch((cause: unknown) => cause);
  expect(malformed).not.toBeInstanceOf(BoardCommandRejected);
  expect(malformed).toMatchObject({ message: 'La réponse du document est invalide. Réessayez.' });
});

it.each([
  { kind: 'rejected', boardId: other, operationId: id, reason: 'revision' },
  { kind: 'rejected', boardId: id, operationId: other, reason: 'revision' },
  { kind: 'rejected', boardId: id, operationId: id, reason: 'unknown' },
  { kind: 'unconfirmed', boardId: id, operationId: id },
  'board document revision has changed',
  new Error('Transport unavailable'),
])('keeps an untrusted or uncertain rejection retryable: %o', async (failure) => {
  const payload: BoardOperationPayload = {
    boardId: id,
    expectedRevision: 1,
    operationId: id,
    command: 'Undo',
  };
  call.mockRejectedValueOnce(failure);
  const error = await applyBoardDocument(payload).catch((cause: unknown) => cause);
  expect(error).toBeInstanceOf(Error);
  expect(error).not.toBeInstanceOf(BoardCommandRejected);
});
