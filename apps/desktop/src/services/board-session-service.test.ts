import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  actOnBoardSession,
  readBoardSessionStatus,
  subscribeBoardSession,
  refreshBoardSession,
  BoardSessionError,
} from './board-session-service';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn<typeof invoke>() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn<typeof listen>() }));
const target = {
  boardId: 'a0000000-0000-4000-8000-000000000001',
  installationId: 'a0000000-0000-4000-8000-000000000002',
  checkpointId: 'a0000000-0000-4000-8000-000000000003',
};
const status = {
  sequence: '9007199254740993',
  current: { boardId: target.boardId, installationId: target.installationId, modified: false },
  state: 'saved',
  attempt: { phase: 'confirmed', target },
  failure: null,
  action: null,
};
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
});
afterEach(() => vi.unstubAllGlobals());
it('decodes exact sequences', async () => {
  vi.mocked(invoke).mockResolvedValue(status);
  expect((await readBoardSessionStatus()).sequence).toBe('9007199254740993');
});
it.each([
  { ...status, extra: true },
  { ...status, current: { ...status.current, modified: true } },
  { ...status, sequence: 9007199254740992 },
])('rejects an incoherent or extra status field: %j', async (wrong) => {
  vi.mocked(invoke).mockResolvedValue(wrong);
  await expect(readBoardSessionStatus()).rejects.toBeInstanceOf(BoardSessionError);
});
it('returns bounded native failures and never exposes arbitrary diagnostic strings', async () => {
  vi.mocked(invoke).mockRejectedValue('busy');
  await expect(actOnBoardSession({ kind: 'recover', target })).rejects.toMatchObject({ reason: 'busy' });
  vi.mocked(invoke).mockRejectedValue('private diagnostic');
  await expect(readBoardSessionStatus()).rejects.toMatchObject({
    reason: 'unavailable',
    message: 'unavailable',
  });
});
it('accepts a new recovered owner but refuses foreign installation and wrong retry owner', async () => {
  const next = { ...target, checkpointId: 'a0000000-0000-4000-8000-000000000004' };
  vi.mocked(invoke).mockResolvedValue({ target: next, capturedSequence: '42' });
  expect((await actOnBoardSession({ kind: 'recover', target })).target).toEqual(next);
  await expect(actOnBoardSession({ kind: 'retry', target })).rejects.toMatchObject({ reason: 'unavailable' });
  vi.mocked(invoke).mockResolvedValue({
    target: { ...next, installationId: next.checkpointId },
    capturedSequence: '42',
  });
  await expect(actOnBoardSession({ kind: 'recover', target })).rejects.toMatchObject({
    reason: 'unavailable',
  });
});
it('turns a malformed event into terminal invalidation instead of retaining saved', async () => {
  const receive = vi.fn<Parameters<typeof subscribeBoardSession>[0]>();
  const stop = vi.fn<() => void>();
  vi.mocked(listen).mockResolvedValue(stop);
  expect(await subscribeBoardSession(receive)).toBe(stop);
  const listener = vi.mocked(listen).mock.calls[0]![1];
  listener({ event: 'fixture', id: 0, payload: status });
  listener({ event: 'fixture', id: 0, payload: { ...status, sequence: 'NaN' } });
  expect(receive.mock.calls[0]![0]).toEqual(status);
  expect(receive.mock.calls[1]![0]).toBeNull();
});
it('requires the refresh reply to match its requested installation and document', async () => {
  const identity = { boardId: target.boardId, installationId: target.installationId };
  const reply = {
    identity,
    status,
    document: {
      boardId: target.boardId,
      name: 'Fixture',
      revision: 1,
      deleted: false,
      nodeCount: 2,
      undoCount: 0,
      redoCount: 0,
    },
    selection: { boardId: target.boardId, revision: 1, selectedCount: 1, activeNodeId: null },
  };
  vi.mocked(invoke).mockResolvedValue(reply);
  expect((await refreshBoardSession(identity)).selection.selectedCount).toBe(1);
  vi.mocked(invoke).mockResolvedValue({ ...reply, selection: { ...reply.selection, revision: 2 } });
  await expect(refreshBoardSession(identity)).rejects.toMatchObject({ reason: 'unavailable' });
});
