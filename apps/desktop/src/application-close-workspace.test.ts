import { expect, it, vi } from 'vitest';
import type { ApplicationCloseSnapshot } from '@infinite-viewer/contracts';
import { ApplicationCloseWorkspace } from './application-close-workspace';
import { BoardDocumentWorkspace } from './board-document-workspace';

const id = 'd0000000-0000-4000-8000-000000000001';
const other = 'd0000000-0000-4000-8000-000000000002';
const notice = (
  revision: string,
  phase: ApplicationCloseSnapshot['phase'] = 'decision',
  requestId = id,
): ApplicationCloseSnapshot => ({
  revision,
  phase,
  requestId: phase === 'idle' || phase === 'failed' ? null : requestId,
  target: phase === 'idle' || phase === 'failed' ? null : 'window',
  error: phase === 'failed' ? 'Échec' : null,
});
function fixture() {
  const boards = new BoardDocumentWorkspace();
  const io = {
    read: vi.fn<() => Promise<ApplicationCloseSnapshot>>(async () => notice('0', 'idle')),
    subscribe: vi.fn<(receive: (s: ApplicationCloseSnapshot) => void) => Promise<() => void>>(
      async (_receive: (s: ApplicationCloseSnapshot) => void) => () => {},
    ),
    decide: vi.fn<(id: string, approved: boolean) => Promise<void>>(
      async (_id: string, _approved: boolean) => {},
    ),
    retry: vi.fn<(target: 'window' | 'application') => Promise<void>>(
      async (_target: 'window' | 'application') => {},
    ),
  };
  const workspace = new ApplicationCloseWorkspace(boards, io);
  return { boards, io, workspace };
}
it('retains the draft and rejects stale initial state and duplicate/promoted requests', async () => {
  const { boards, io, workspace } = fixture();
  const decision = Promise.withResolvers<boolean>();
  const confirm = vi.fn<() => Promise<boolean>>(() => decision.promise);
  boards.protectDraft(confirm);
  workspace.accept(notice('9007199254740993'));
  workspace.accept(notice('9007199254740992', 'idle'));
  workspace.accept({ ...notice('9007199254740994'), target: 'application' });
  expect(boards.getSnapshot().closing).toBe(true);
  expect(confirm).toHaveBeenCalledOnce();
  expect(io.decide).not.toHaveBeenCalled();
  decision.resolve(false);
  await vi.waitFor(() => expect(io.decide).toHaveBeenCalledWith(id, false));
  expect(boards.getSnapshot().closing).toBe(true); // only a native snapshot may reopen
  workspace.accept(notice('9007199254740995', 'idle'));
  expect(boards.getSnapshot().closing).toBe(false);
});
it('does not apply an old agreement to a replacement editor', async () => {
  const { boards, io, workspace } = fixture();
  const decision = Promise.withResolvers<boolean>();
  const release = boards.protectDraft(() => decision.promise);
  workspace.accept(notice('1'));
  boards.protectDraft(async () => false);
  release();
  decision.resolve(true);
  await vi.waitFor(() => expect(io.decide).toHaveBeenCalledWith(id, false));
});
it('ignores old decisions after recovery and a newer request', async () => {
  const { boards, io, workspace } = fixture();
  const decision = Promise.withResolvers<boolean>();
  boards.protectDraft(() => decision.promise);
  workspace.accept(notice('1'));
  workspace.accept(notice('2', 'failed'));
  workspace.accept(notice('3', 'decision', other));
  decision.resolve(true);
  await vi.waitFor(() => expect(io.decide).toHaveBeenCalledWith(other, false));
  expect(io.decide).not.toHaveBeenCalledWith(id, true);
});
it('blocks board navigation and content commands until native recovery', async () => {
  const { boards, workspace } = fixture();
  workspace.accept(notice('1'));
  expect(await boards.command({ CreateDocument: { name: 'Blocked' } })).toBe(false);
  workspace.accept(notice('2', 'draining'));
  expect(boards.getSnapshot().closing).toBe(true);
  workspace.accept(notice('3', 'failed'));
  expect(boards.getSnapshot().closing).toBe(false);
});
it('subscribes before the initial read and disposes late setup without reading', async () => {
  const { io, workspace } = fixture();
  const setup = Promise.withResolvers<() => void>();
  const stop = vi.fn<() => void>();
  io.subscribe.mockReturnValue(setup.promise);
  const disconnect = workspace.connect();
  disconnect();
  setup.resolve(stop);
  await vi.waitFor(() => expect(stop).toHaveBeenCalledOnce());
  expect(io.read).not.toHaveBeenCalled();
});
it('retains native admission on a lost approval reply and accepts a later drain', async () => {
  const { boards, io, workspace } = fixture();
  io.decide.mockRejectedValue(new Error('reply lost'));
  io.read.mockResolvedValue(notice('2', 'draining'));
  workspace.accept(notice('1'));
  await vi.waitFor(() => expect(workspace.getSnapshot().phase).toBe('draining'));
  expect(boards.getSnapshot().closing).toBe(true);
  expect(io.decide).toHaveBeenCalledOnce();
});

it('listens before reading and ignores an initial failure after a newer live state', async () => {
  const { io, workspace } = fixture();
  const initial = Promise.withResolvers<ApplicationCloseSnapshot>();
  io.read.mockReturnValue(initial.promise);
  const disconnect = workspace.connect();
  await vi.waitFor(() => expect(io.read).toHaveBeenCalledOnce());
  expect(io.subscribe).toHaveBeenCalledBefore(io.read);
  const receive = io.subscribe.mock.calls[0]![0];
  receive(notice('3', 'draining'));
  initial.reject(new Error('obsolete initial read failure'));
  await Promise.resolve();
  await Promise.resolve();
  expect(workspace.getSnapshot()).toMatchObject({ phase: 'draining', error: null });
  disconnect();
});
