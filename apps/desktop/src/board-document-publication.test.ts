import { expect, it, vi } from 'vitest';
import type { BoardDocumentStatus, BoardCameraPublication } from '@infinite-viewer/contracts';
import { BoardDocumentWorkspace } from './board-document-workspace';
import type {
  applyBoardDocument,
  readBoardDocument,
  listBoardDocuments,
} from './services/board-document-service';

const id = 'd0000000-0000-4000-8000-000000000001';
const other = 'd0000000-0000-4000-8000-000000000002';
const doc: BoardDocumentStatus = {
  boardId: id,
  name: 'Board',
  revision: 2,
  deleted: false,
  nodeCount: 3,
  undoCount: 1,
  redoCount: 0,
};
function fixture() {
  const io = {
    read: vi.fn<typeof readBoardDocument>(async () => doc),
    list: vi.fn<typeof listBoardDocuments>(async () => ({ documents: [doc], nextAfterId: null })),
    apply: vi.fn<typeof applyBoardDocument>(),
    uuid: () => id,
    leave: vi.fn<(id: string) => Promise<void>>(async () => {}),
  };
  return { io, workspace: new BoardDocumentWorkspace(io) };
}
const notice = (revision: number, boardId = id): BoardCameraPublication => ({
  boardId,
  previousRevision: revision - 1,
  revision,
  selection: { boardId, revision, selectedCount: 3, activeNodeId: id },
});
it('reads current metadata when the initial native snapshot exposes a missed revision without a camera-step proof', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.read.mockResolvedValue({ ...doc, revision: 5, name: 'New content', nodeCount: 8 });
  workspace.acceptCameraPublication({ ...notice(5), previousRevision: 5 });
  await vi.waitFor(() => expect(workspace.getSnapshot().active?.revision).toBe(5));
  expect(workspace.getSnapshot().active).toMatchObject({ name: 'New content', nodeCount: 8 });
  expect(io.read).toHaveBeenCalledTimes(2);
});

it('keeps a newer semantic result when refresh resolves from an older catalogue snapshot', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const read = Promise.withResolvers<BoardDocumentStatus>();
  io.read.mockReturnValueOnce(read.promise);
  const refreshing = workspace.refresh();
  await vi.waitFor(() => expect(io.read).toHaveBeenCalledTimes(2));
  workspace.gestureResult({
    active: false,
    document: { ...doc, revision: 4, name: 'New', operationId: id, committedRevision: 4, replayed: false },
  });
  read.resolve(doc);
  await refreshing;
  expect(workspace.getSnapshot().active).toMatchObject({ revision: 4, name: 'New' });
  expect(workspace.getSnapshot().documents[0]).toMatchObject({ revision: 4, name: 'New' });
});
it('accepts an operation receipt without rolling back a newer native revision', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const apply = Promise.withResolvers<Awaited<ReturnType<typeof applyBoardDocument>>>();
  io.apply.mockReturnValueOnce(apply.promise);
  const command = workspace.command('Undo');
  await vi.waitFor(() => expect(io.apply).toHaveBeenCalledOnce());
  workspace.gestureResult({
    active: false,
    document: { ...doc, revision: 4, operationId: id, committedRevision: 4, replayed: false },
  });
  apply.resolve({ ...doc, revision: 3, operationId: id, committedRevision: 3, replayed: false });
  expect(await command).toBe(true);
  expect(workspace.getSnapshot().active?.revision).toBe(4);
});
it('does not reopen the same document at an older revision after a crossed result', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const read = Promise.withResolvers<BoardDocumentStatus>();
  io.read.mockReturnValueOnce(read.promise);
  const opening = workspace.open(id);
  workspace.gestureResult({
    active: false,
    document: { ...doc, revision: 4, operationId: id, committedRevision: 4, replayed: false },
  });
  read.resolve(doc);
  await opening;
  expect(workspace.getSnapshot().active?.revision).toBe(4);
});
it('advances camera metadata and selection without consuming the exact unresolved mutation', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new Error('lost reply'));
  await workspace.command('Undo');
  const original = io.apply.mock.calls[0]![0];
  workspace.acceptCameraPublication(notice(3));
  expect(workspace.getSnapshot()).toMatchObject({
    active: { revision: 3 },
    retryable: true,
    selection: { revision: 3, selectedCount: 3 },
  });
  io.apply.mockResolvedValueOnce({
    ...doc,
    revision: 3,
    operationId: original.operationId,
    committedRevision: 3,
    replayed: true,
  });
  await workspace.retry();
  expect(io.apply.mock.calls[1]![0]).toBe(original);
  expect(original.expectedRevision).toBe(2);
});
it('ignores duplicate camera selections and never reactivates a departed document', async () => {
  const { workspace } = fixture();
  await workspace.open(id);
  workspace.acceptCameraPublication(notice(3));
  workspace.acceptSelection({ boardId: id, revision: 3, selectedCount: 0, activeNodeId: null });
  workspace.acceptCameraPublication(notice(3));
  expect(workspace.getSnapshot().selection?.selectedCount).toBe(0);
  await workspace.close();
  workspace.acceptCameraPublication(notice(4));
  expect(workspace.getSnapshot().active).toBeNull();
  expect(workspace.getSnapshot().documents[0]?.revision).toBe(4);
});
it('reads through a missed content revision and coalesces publication reads without losing newer evidence', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const first = Promise.withResolvers<BoardDocumentStatus>();
  io.read.mockReturnValueOnce(first.promise);
  workspace.acceptCameraPublication(notice(5));
  workspace.acceptCameraPublication(notice(6));
  expect(io.read).toHaveBeenCalledTimes(2);
  io.read.mockResolvedValue({ ...doc, revision: 6, name: 'Content changed', nodeCount: 5 });
  first.resolve({ ...doc, revision: 5, name: 'Content changed', nodeCount: 5 });
  await vi.waitFor(() => expect(workspace.getSnapshot().active?.revision).toBe(6));
  expect(workspace.getSnapshot().active).toMatchObject({ name: 'Content changed', nodeCount: 5 });
  expect(io.read).toHaveBeenCalledTimes(2);
});
it('keeps a new document active while a previous document publication is reconciled', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.read.mockResolvedValue({ ...doc, boardId: other });
  await workspace.open(other);
  workspace.acceptCameraPublication(notice(3));
  expect(workspace.getSnapshot().active?.boardId).toBe(other);
  expect(workspace.getSnapshot().documents.find((row) => row.boardId === id)?.revision).toBe(3);
});

it.each(['open', 'create'] as const)(
  'suspends the outgoing scene during %s so its camera publication cannot reopen it',
  async (mode) => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    const leave = Promise.withResolvers<void>();
    io.leave.mockReturnValueOnce(leave.promise);
    io.uuid = () => other;
    io.read.mockImplementation(async (boardId) => ({ ...doc, boardId }));
    io.apply.mockResolvedValue({
      ...doc,
      boardId: other,
      revision: 0,
      operationId: id,
      committedRevision: 0,
      replayed: false,
    });
    const switching =
      mode === 'open' ? workspace.open(other) : workspace.command({ CreateDocument: { name: 'New' } });
    workspace.acceptCameraPublication(notice(3));
    expect(workspace.getSnapshot().active).toBeNull();
    leave.resolve();
    await switching;
    expect(workspace.getSnapshot().active?.boardId).toBe(other);
  },
);

it('restores the newest outgoing revision after a failed switch, even when recovery read fails', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const leave = Promise.withResolvers<void>();
  io.leave.mockReturnValueOnce(leave.promise);
  const switching = workspace.open(other);
  workspace.acceptCameraPublication(notice(3));
  io.read.mockRejectedValueOnce(new Error('read failed'));
  leave.reject(new Error('departure failed'));
  await switching;
  expect(workspace.getSnapshot()).toMatchObject({
    active: { boardId: id, revision: 3 },
    busy: false,
    error: 'departure failed',
  });
});
it('preserves inspection and exact retry ownership when publication reconciliation fails', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new Error('lost reply'));
  await workspace.command('Undo');
  const captured = io.apply.mock.calls[0]![0];
  io.read.mockRejectedValueOnce(new Error('unavailable'));
  workspace.acceptCameraPublication(notice(7));
  await vi.waitFor(() => expect(workspace.getSnapshot().error).toContain('synchronisée'));
  expect(workspace.getSnapshot()).toMatchObject({ active: doc, retryable: true });
  await workspace.open(other);
  expect(workspace.getSnapshot().active?.boardId).toBe(id);
  io.apply.mockResolvedValueOnce({
    ...doc,
    revision: 3,
    operationId: captured.operationId,
    committedRevision: 3,
    replayed: true,
  });
  await workspace.retry();
  expect(io.apply.mock.calls[1]![0]).toBe(captured);
});
