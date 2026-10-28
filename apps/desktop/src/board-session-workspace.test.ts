import { expect, it, vi } from 'vitest';
import type {
  BoardSessionStatus,
  BoardSessionRefresh,
  BoardSessionConfirmation,
  BoardSessionIdentity,
  BoardSessionAction,
  BoardOperationPayload,
  BoardOperationResult,
  BoardGestureResult,
} from '@infinite-viewer/contracts';
import { BoardDocumentWorkspace } from './board-document-workspace';
import { BoardSessionWorkspace } from './board-session-workspace';
import { BoardSessionError } from './services/board-session-service';
import { createBoardGestureRunner } from './hooks/board-gesture-runner';

const id = 'a0000000-0000-4000-8000-000000000001';
const installationId = 'a0000000-0000-4000-8000-000000000002';
const target = { boardId: id, installationId, checkpointId: 'a0000000-0000-4000-8000-000000000003' };
const document = {
  boardId: id,
  revision: 4,
  name: 'Test',
  deleted: false,
  nodeCount: 2,
  undoCount: 0,
  redoCount: 0,
};
const selection = (count: number) => ({ boardId: id, revision: 4, selectedCount: count, activeNodeId: null });
const saved = (sequence = '1'): BoardSessionStatus => ({
  sequence,
  current: { boardId: id, installationId, modified: false },
  state: 'saved',
  attempt: { phase: 'confirmed', target },
  failure: null,
  action: null,
});
const rejected = (): BoardSessionStatus => ({
  ...saved(),
  state: 'recoveryRequired',
  attempt: { phase: 'rejected', target },
  failure: { ...target, kind: 'rejected', reason: 'revision' },
  action: { kind: 'recover', target },
});
const projection = (status = saved(), count = 2): BoardSessionRefresh => ({
  identity: { boardId: status.current!.boardId, installationId: status.current!.installationId },
  status,
  document,
  selection: selection(count),
});
async function fixture(status = saved()) {
  const select = vi.fn<() => Promise<ReturnType<typeof selection>>>(async () => selection(2));
  const boards = new BoardDocumentWorkspace({
    list: async () => ({ documents: [document], nextAfterId: null }),
    read: async () => document,
    apply: vi.fn<(payload: BoardOperationPayload) => Promise<BoardOperationResult>>(),
    uuid: () => target.checkpointId,
    leave: async () => undefined,
    selection: select,
  });
  await boards.open(id);
  boards.acceptSelection(selection(2));
  type Receive = (value: BoardSessionStatus | null) => void;
  let receive: Receive | null = null;
  const stop = vi.fn<() => void>();
  const io = {
    read: vi.fn<() => Promise<BoardSessionStatus>>(async () => status),
    subscribe: vi.fn<(callback: Receive) => Promise<() => void>>(async (callback) => {
      receive = callback;
      return stop;
    }),
    act: vi.fn<(request: BoardSessionAction) => Promise<BoardSessionConfirmation>>(async () => ({
      target,
      capturedSequence: '42',
    })),
    refresh: vi.fn<(identity: BoardSessionIdentity) => Promise<BoardSessionRefresh>>(async () =>
      projection(status),
    ),
  };
  const workspace = new BoardSessionWorkspace(boards, io);
  return {
    boards,
    workspace,
    io,
    stop,
    select,
    emit: (value: BoardSessionStatus | null) => receive?.(value),
  };
}
async function ready(workspace: BoardSessionWorkspace) {
  await vi.waitFor(() => expect(workspace.getSnapshot().ready).toBe(true));
}

it('keeps recovery projection authoritative when a passive scene selection read finishes first', async () => {
  const f = await fixture(rejected());
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.workspace.getSnapshot().selectionError).toBe(false));
  f.io.read.mockResolvedValue(saved('2'));
  f.select.mockResolvedValue(selection(1));
  f.io.refresh.mockImplementationOnce(async () => {
    await f.boards.readSelection({ boardId: id, revision: document.revision });
    return projection(saved('2'), 1);
  });
  await f.workspace.perform();
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
  expect(f.workspace.getSnapshot()).toMatchObject({ selectionError: false, status: { state: 'saved' } });
  disconnect();
});

it('ignores an older passive scene read after the recovery projection has committed', async () => {
  const f = await fixture(rejected());
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.workspace.getSnapshot().selectionError).toBe(false));
  const pending = Promise.withResolvers<ReturnType<typeof selection>>();
  f.select.mockReturnValueOnce(pending.promise);
  const read = f.boards.readSelection({ boardId: id, revision: document.revision });
  f.io.read.mockResolvedValue(saved('2'));
  f.io.refresh.mockResolvedValue(projection(saved('2'), 1));
  await f.workspace.perform();
  pending.resolve(selection(2));
  await read;
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
  expect(f.workspace.getSnapshot().selectionError).toBe(false);
  disconnect();
});

it('projects only the strict IPC identity from a current status carrying modified', async () => {
  const f = await fixture();
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.io.refresh).toHaveBeenCalledOnce());
  expect(f.io.refresh).toHaveBeenCalledWith({ boardId: id, installationId });
  await f.workspace.refresh();
  expect(f.io.refresh.mock.calls).toEqual([
    [{ boardId: id, installationId }],
    [{ boardId: id, installationId }],
  ]);
  disconnect();
});

it('cannot read Saved or act after subscription setup has failed', async () => {
  const f = await fixture(rejected());
  f.io.subscribe.mockRejectedValue(new Error('subscription unavailable'));
  const disconnect = f.workspace.connect();
  await vi.waitFor(() => expect(f.workspace.getSnapshot().terminal).toBe(true));
  expect(await f.workspace.refresh()).toBe(false);
  await f.workspace.perform();
  expect(f.workspace.getSnapshot()).toMatchObject({ ready: false, status: null, error: expect.any(String) });
  expect(f.io.read).not.toHaveBeenCalled();
  expect(f.io.refresh).not.toHaveBeenCalled();
  expect(f.io.act).not.toHaveBeenCalled();
  disconnect();
});

it('never supersedes an in-flight user selection with a same-revision projection', async () => {
  const f = await fixture();
  f.boards.setSessionInstallation(target);
  const old = f.boards.prepareSessionRefresh(target)!;
  const selectionReply = Promise.withResolvers<ReturnType<typeof selection>>();
  f.select.mockReturnValue(selectionReply.promise);
  const pending = f.boards.select({ type: 'clear' });
  expect(f.boards.prepareSessionRefresh(target)).toBeNull();
  expect(old(projection(saved(), 2))).toBe(false);
  selectionReply.resolve(selection(0));
  await pending;
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(0);
  expect(old(projection(saved(), 2))).toBe(false);
  expect(f.boards.prepareSessionRefresh(target)).not.toBeNull();
});

it('an idempotent old runner release cannot retire a newer gesture guard', async () => {
  const f = await fixture();
  f.boards.setSessionInstallation(target);
  const old = f.boards.beginGesture();
  const current = f.boards.beginGesture();
  old();
  old();
  expect(f.boards.prepareSessionRefresh(target)).toBeNull();
  current();
  expect(f.boards.prepareSessionRefresh(target)).not.toBeNull();
});

it('subscribes before reading and rejects old reads beyond JS numeric precision', async () => {
  const f = await fixture();
  const initial = Promise.withResolvers<BoardSessionStatus>();
  f.io.read.mockReturnValue(initial.promise);
  const disconnect = f.workspace.connect();
  await vi.waitFor(() => expect(f.io.read).toHaveBeenCalledOnce());
  expect(f.io.subscribe).toHaveBeenCalledBefore(f.io.read);
  f.emit({
    ...saved('9007199254740993'),
    state: 'modified',
    current: { ...saved().current!, modified: true },
  });
  initial.resolve(saved('9007199254740992'));
  await initial.promise;
  expect(f.workspace.getSnapshot().status?.state).toBe('modified');
  expect(f.workspace.getSnapshot().status?.sequence).toBe('9007199254740993');
  disconnect();
});

it('terminal invalidation rejects in-flight replies and persists through disconnect/reconnect', async () => {
  const f = await fixture();
  const initial = Promise.withResolvers<BoardSessionStatus>();
  f.io.read.mockReturnValue(initial.promise);
  const disconnect = f.workspace.connect();
  await vi.waitFor(() => expect(f.io.read).toHaveBeenCalled());
  f.emit(null);
  initial.resolve(saved('999'));
  await initial.promise;
  disconnect();
  f.io.read.mockResolvedValue(saved('1000'));
  const second = f.workspace.connect();
  f.emit(saved('1001'));
  await f.workspace.perform();
  expect(f.workspace.getSnapshot()).toMatchObject({
    terminal: true,
    status: null,
    error: expect.any(String),
  });
  expect(f.io.act).not.toHaveBeenCalled();
  expect(f.io.read).toHaveBeenCalledOnce();
  second();
});

it('unsubscribes a late setup and cannot publish from its disposed connection', async () => {
  const f = await fixture();
  const setup = Promise.withResolvers<() => void>();
  f.io.subscribe.mockReturnValue(setup.promise);
  const disconnect = f.workspace.connect();
  disconnect();
  setup.resolve(f.stop);
  await vi.waitFor(() => expect(f.stop).toHaveBeenCalledOnce());
  f.emit(saved('10'));
  expect(f.io.read).not.toHaveBeenCalled();
  expect(f.workspace.getSnapshot().status).toBeNull();
});

it('coalesces clicks, retains the original failure while saving, and refreshes an equal-revision selection', async () => {
  const f = await fixture(rejected());
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.io.refresh).toHaveBeenCalled());
  f.boards.reportSceneError();
  const contentError = f.boards.getSnapshot().error;
  const action = Promise.withResolvers<BoardSessionConfirmation>();
  f.io.act.mockReturnValue(action.promise);
  const pending = f.workspace.perform();
  await f.workspace.perform();
  expect(f.io.act).toHaveBeenCalledOnce();
  f.emit({
    ...rejected(),
    sequence: '2',
    state: 'saving',
    attempt: { phase: 'saving', target },
    action: null,
  });
  expect(f.workspace.getSnapshot().status?.failure?.checkpointId).toBe(target.checkpointId);
  const current: BoardSessionStatus = {
    ...saved('3'),
    current: { ...saved().current!, modified: true },
    state: 'modified',
  };
  f.io.read.mockResolvedValue(current);
  f.io.refresh.mockResolvedValue(projection(current, 1));
  action.resolve({ target: { ...target, checkpointId: crypto.randomUUID() }, capturedSequence: '42' });
  await pending;
  expect(f.workspace.getSnapshot()).toMatchObject({
    pending: false,
    status: { state: 'modified', failure: null },
  });
  expect(f.boards.getSnapshot().active?.revision).toBe(4);
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
  expect(f.boards.getSnapshot().error).toBe(contentError);
  disconnect();
});

for (const reason of ['busy', 'stale', 'unavailable'] as const) {
  it(`reads authoritative status after ${reason}, including selection after a lost recovery reply`, async () => {
    const f = await fixture(rejected());
    const disconnect = f.workspace.connect();
    await ready(f.workspace);
    f.io.act.mockRejectedValue(new BoardSessionError(reason));
    f.io.read.mockResolvedValue(saved('2'));
    f.io.refresh.mockResolvedValue(projection(saved('2'), 1));
    await f.workspace.perform();
    expect(f.io.read).toHaveBeenCalledTimes(2);
    expect(f.workspace.getSnapshot()).toMatchObject({
      pending: false,
      error: null,
      status: { state: 'saved' },
    });
    expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
    disconnect();
  });
}

it('cannot revive status or selection when terminal invalidation arrives during an action', async () => {
  const f = await fixture(rejected());
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  const response = Promise.withResolvers<BoardSessionConfirmation>();
  f.io.act.mockReturnValue(response.promise);
  const pending = f.workspace.perform();
  f.emit(null);
  response.resolve({ target, capturedSequence: '42' });
  await pending;
  expect(f.workspace.getSnapshot()).toMatchObject({
    terminal: true,
    pending: false,
    status: { state: 'recoveryRequired' },
  });
  expect(f.io.read).toHaveBeenCalledOnce();
  disconnect();
});

it('an older failed read cannot hide a newer valid status event', async () => {
  const f = await fixture();
  const read = Promise.withResolvers<BoardSessionStatus>();
  f.io.read.mockReturnValue(read.promise);
  const disconnect = f.workspace.connect();
  await vi.waitFor(() => expect(f.io.read).toHaveBeenCalled());
  f.emit(saved('10'));
  read.reject(new Error('old read failed'));
  await vi.waitFor(() => expect(f.workspace.getSnapshot().status?.sequence).toBe('10'));
  expect(f.workspace.getSnapshot().error).toBeNull();
  disconnect();
});

it('cannot apply an old projection after reinstalling the same board', async () => {
  const f = await fixture();
  const old = Promise.withResolvers<BoardSessionRefresh>();
  f.io.refresh.mockReturnValueOnce(old.promise);
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.io.refresh).toHaveBeenCalledOnce());
  const newer = { ...saved('2'), current: { ...saved().current!, installationId: crypto.randomUUID() } };
  f.io.refresh.mockResolvedValue(projection(newer, 2));
  f.emit(newer);
  await vi.waitFor(() => expect(f.io.refresh).toHaveBeenCalledTimes(2));
  old.resolve(projection(saved(), 0));
  await old.promise;
  expect(f.workspace.getSnapshot().status?.current?.installationId).toBe(newer.current.installationId);
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(2);
  disconnect();
});

it('selection responses and gesture starts invalidate previously prepared recovery projections', async () => {
  const f = await fixture();
  f.boards.setSessionInstallation(target);
  const first = f.boards.prepareSessionRefresh(target)!;
  f.boards.acceptSelection(selection(1));
  expect(first(projection(saved(), 0))).toBe(false);
  const second = f.boards.prepareSessionRefresh(target)!;
  f.boards.gestureBusy();
  expect(second(projection(saved(), 0))).toBe(false);
  f.boards.gestureResult({ active: false, document: null, selection: selection(1) });
  expect(second(projection(saved(), 0))).toBe(false);
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
});

it('closing the visible board invalidates a pending same-revision refresh', async () => {
  const f = await fixture();
  f.boards.setSessionInstallation(target);
  const commit = f.boards.prepareSessionRefresh(target)!;
  await f.boards.close();
  await f.boards.open(id);
  expect(commit(projection())).toBe(false);
});

it('a real Begin fences delayed and newly requested projections until its End has published', async () => {
  const f = await fixture();
  f.boards.setSessionInstallation(target);
  const commit = f.boards.prepareSessionRefresh(target)!;
  const delayed = Promise.withResolvers<BoardSessionRefresh>();
  const committed = delayed.promise.then(commit);
  const context = { boardId: id, revision: 4, scopeGeneration: 1 };
  const scope = Promise.withResolvers<typeof context>();
  const onCommit = vi.fn<(result: BoardGestureResult) => void>((result) => {
    expect(f.boards.prepareSessionRefresh(target)).toBeNull();
    f.boards.gestureResult(result);
  });
  const apply = vi.fn<() => Promise<BoardGestureResult>>(async () => ({ active: false, document: null }));
  const runner = createBoardGestureRunner(
    {
      context,
      onBegin: f.boards.beginGesture,
      onBusy: f.boards.gestureBusy,
      onCommit,
      onError: f.boards.gestureError,
    },
    { scope: async () => scope.promise, apply, uuid: () => target.checkpointId },
  );
  runner.enqueue({ type: 'begin', x: 10, y: 10, pan: false });
  delayed.resolve(projection(saved(), 0));
  expect(await committed).toBe(false);
  expect(f.boards.prepareSessionRefresh(target)).toBeNull();
  expect(f.boards.getSnapshot().busy).toBe(false);
  scope.resolve(context);
  await vi.waitFor(() => expect(apply).toHaveBeenCalledOnce());
  expect(f.boards.prepareSessionRefresh(target)).toBeNull();
  runner.enqueue({ type: 'end' });
  await vi.waitFor(() => expect(onCommit).toHaveBeenCalledOnce());
  expect(f.boards.prepareSessionRefresh(target)).not.toBeNull();
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(2);
  runner.dispose();
});

it('keeps a skipped recovery refresh visible after a pending selection fails, until a fresh projection applies', async () => {
  const f = await fixture(rejected());
  const disconnect = f.workspace.connect();
  await ready(f.workspace);
  await vi.waitFor(() => expect(f.workspace.getSnapshot().selectionError).toBe(false));
  const result = Promise.withResolvers<ReturnType<typeof selection>>();
  f.select.mockReturnValue(result.promise);
  const selecting = f.boards.select({ type: 'clear' });
  f.io.read.mockResolvedValue(saved('2'));
  f.io.refresh.mockResolvedValue(projection(saved('2'), 1));
  await f.workspace.perform();
  expect(f.io.refresh).toHaveBeenCalledOnce();
  expect(f.workspace.getSnapshot()).toMatchObject({ selectionError: true, status: { state: 'saved' } });
  result.reject(new Error('selection reply lost'));
  await selecting;
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(2);
  expect(f.workspace.getSnapshot().selectionError).toBe(true);
  expect(f.io.read).toHaveBeenCalledTimes(2);
  await f.workspace.refresh();
  expect(f.workspace.getSnapshot().selectionError).toBe(false);
  expect(f.boards.getSnapshot().selection?.selectedCount).toBe(1);
  disconnect();
});
