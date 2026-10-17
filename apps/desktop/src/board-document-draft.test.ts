import { expect, it, vi } from 'vitest';
import { BoardDocumentWorkspace } from './board-document-workspace';
import type { BoardDocumentStatus } from '@infinite-viewer/contracts';
import type {
  applyBoardDocument,
  readBoardDocument,
  listBoardDocuments,
  leaveBoardDocument,
} from './services/board-document-service';

const id = 'd0000000-0000-4000-8000-000000000001';
const other = 'd0000000-0000-4000-8000-000000000002';
const doc: BoardDocumentStatus = {
  boardId: id,
  name: 'Fixture',
  revision: 2,
  deleted: false,
  nodeCount: 1,
  undoCount: 1,
  redoCount: 0,
};
async function fixture() {
  const io = {
    read: vi.fn<typeof readBoardDocument>(async (boardId) => ({ ...doc, boardId })),
    list: vi.fn<typeof listBoardDocuments>(async () => ({ documents: [doc], nextAfterId: null })),
    leave: vi.fn<typeof leaveBoardDocument>(async () => {}),
    apply: vi.fn<typeof applyBoardDocument>(async (payload) => ({
      ...doc,
      boardId: payload.boardId,
      revision: 3,
      operationId: payload.operationId,
      committedRevision: 3,
      replayed: false,
    })),
    uuid: () => other,
  };
  const workspace = new BoardDocumentWorkspace(io);
  await workspace.open(id);
  return { workspace, io };
}
it.each(['open', 'close', 'create'] as const)(
  'keeps the active document until its draft approves %s',
  async (action) => {
    const { workspace, io } = await fixture();
    const decision = Promise.withResolvers<boolean>();
    const confirm = vi.fn<() => Promise<boolean>>(() => decision.promise);
    workspace.protectDraft(confirm);
    const leaving =
      action === 'open'
        ? workspace.open(other)
        : action === 'close'
          ? workspace.close()
          : workspace.command({ CreateDocument: { name: 'New' } });
    expect(confirm).toHaveBeenCalledOnce();
    expect(workspace.getSnapshot().active).toEqual(doc);
    expect(io.leave).not.toHaveBeenCalled();
    decision.resolve(false);
    await leaving;
    expect(workspace.getSnapshot().active).toEqual(doc);
    expect(io.apply).not.toHaveBeenCalled();
  },
);
it('allows only one pending departure and continues the approved action without losing its command contents', async () => {
  const { workspace, io } = await fixture();
  const decision = Promise.withResolvers<boolean>();
  const confirm = vi.fn<() => Promise<boolean>>(() => decision.promise);
  const release = workspace.protectDraft(confirm);
  const command = { Rename: { name: 'Original' } };
  const changing = workspace.command(command);
  command.Rename.name = 'Replaced';
  await workspace.open(other);
  expect(confirm).toHaveBeenCalledOnce();
  release();
  decision.resolve(true);
  expect(await changing).toBe(true);
  expect(io.apply.mock.calls[0]?.[0].command).toEqual({ Rename: { name: 'Original' } });
  expect(io.leave).not.toHaveBeenCalled();
});
it('does not apply old approval to a newly registered editor or clear it through stale cleanup', async () => {
  const { workspace, io } = await fixture();
  const decision = Promise.withResolvers<boolean>();
  const oldRelease = workspace.protectDraft(() => decision.promise);
  const leaving = workspace.close();
  const newer = vi.fn<() => Promise<boolean>>(async () => false);
  workspace.protectDraft(newer);
  oldRelease();
  decision.resolve(true);
  await leaving;
  await workspace.close();
  expect(newer).toHaveBeenCalledOnce();
  expect(io.leave).not.toHaveBeenCalled();
});
it('rechecks accepted work after approval and never bypasses a mutation barrier', async () => {
  const { workspace, io } = await fixture();
  const decision = Promise.withResolvers<boolean>();
  workspace.protectDraft(() => decision.promise);
  const leaving = workspace.close();
  workspace.gestureBusy();
  decision.resolve(true);
  await leaving;
  expect(io.leave).not.toHaveBeenCalled();
  expect(workspace.getSnapshot().active).toEqual(doc);
});
it.each(['refresh', 'publication'] as const)(
  'keeps the editor owner when %s discovers a removed document',
  async (action) => {
    const { workspace, io } = await fixture();
    const release = workspace.protectDraft(async () => false);
    io.read.mockResolvedValue({ ...doc, revision: 5, deleted: true });
    if (action === 'refresh') await workspace.refresh();
    else
      workspace.acceptCameraPublication({ boardId: id, previousRevision: 5, revision: 5, selection: null });
    await vi.waitFor(() => expect(workspace.getSnapshot().error).toContain('brouillon est conservé'));
    expect(workspace.getSnapshot().active).toEqual(doc);
    release();
    await workspace.close();
    expect(workspace.getSnapshot().active).toBeNull();
  },
);
it('keeps the draft and document if its confirmation provider fails', async () => {
  const { workspace, io } = await fixture();
  workspace.protectDraft(async () => {
    throw new Error('provider unavailable');
  });
  await workspace.close();
  expect(io.leave).not.toHaveBeenCalled();
  expect(workspace.getSnapshot()).toMatchObject({
    active: doc,
    busy: false,
    error: expect.stringContaining('brouillon est conservé'),
  });
});
