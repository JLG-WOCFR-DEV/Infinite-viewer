import {
  BoardRevisionConflict,
  BoardCommandRejected,
  BoardCheckpointBlocked,
} from './services/board-document-service';
import type {
  listBoardDocuments,
  readBoardDocument,
  leaveBoardDocument,
  applyBoardDocument,
  retryBoardCheckpoint,
} from './services/board-document-service';
import { describe, expect, it, vi } from 'vitest';
import { BoardDocumentWorkspace } from './board-document-workspace';
import type {
  resizeBoardSelection,
  readBoardSizeContext,
  cancelBoardSize,
} from './services/board-size-service';
import type {
  BoardOperationPayload,
  BoardDocumentStatus,
  BoardNoteCommand,
} from '@infinite-viewer/contracts';
const id = 'd0000000-0000-4000-8000-000000000001';
const doc: BoardDocumentStatus = {
  boardId: id,
  name: 'Voyage',
  revision: 2,
  deleted: false,
  undoCount: 1,
  redoCount: 0,
  nodeCount: 3,
};
function fixture() {
  const io = {
    list: vi.fn<typeof listBoardDocuments>(async () => ({ documents: [doc], nextAfterId: null })),
    read: vi.fn<typeof readBoardDocument>(async () => doc),
    uuid: () => id,
    leave: vi.fn<typeof leaveBoardDocument>(async () => {}),
    retryCheckpoint: vi.fn<typeof retryBoardCheckpoint>(async () => null),
    apply: vi.fn<typeof applyBoardDocument>(async (payload: BoardOperationPayload) => ({
      ...doc,
      revision: 3,
      operationId: payload.operationId,
      committedRevision: 3,
      replayed: false,
    })),
  };
  return { workspace: new BoardDocumentWorkspace(io), io };
}
describe('revision-fenced note drafts', () => {
  const context = { boardId: id, revision: doc.revision };
  const note = () =>
    ({
      EditNodes: { mutations: [{ SetNote: { id, text: '  Brouillon\n中文  ' } }] },
    }) satisfies BoardNoteCommand;

  it('never refreshes a draft revision before writing and keeps native conflicts definite', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    io.read.mockResolvedValue({ ...doc, revision: 5 });
    io.apply.mockRejectedValueOnce(new BoardRevisionConflict());
    expect(await workspace.editNote(note(), context)).toBe(false);
    expect(io.read).toHaveBeenCalledTimes(1);
    expect(io.apply.mock.calls[0]![0].expectedRevision).toBe(2);
    expect(workspace.getSnapshot()).toMatchObject({ active: doc, retryable: false });
    await workspace.retry();
    expect(io.apply).toHaveBeenCalledTimes(1);
  });

  it('refuses generic, stale, foreign, closed and deleted-document edits without sending them', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    expect(await workspace.command(note())).toBe(false);
    expect(await workspace.editNote(note(), { ...context, revision: 1 })).toBe(false);
    expect(
      await workspace.editNote(note(), { ...context, boardId: 'd0000000-0000-4000-8000-000000000002' }),
    ).toBe(false);
    await workspace.close();
    expect(await workspace.editNote(note(), context)).toBe(false);
    io.read.mockResolvedValue({ ...doc, deleted: true });
    await workspace.open(id);
    expect(await workspace.editNote(note(), context)).toBe(false);
    expect(io.apply).not.toHaveBeenCalled();
  });

  it('owns nested text and placement before awaiting and retries the exact envelope after a lost reply', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    const command = {
      EditNodes: {
        mutations: [
          {
            AddNote: {
              id,
              text: 'Original',
              parent: null,
              transform: { rect: { x: 40, y: 50, width: 320, height: 220 }, rotation_degrees: 0, crop: null },
            },
          },
        ],
      },
    } satisfies BoardNoteCommand;
    io.apply.mockRejectedValueOnce(new Error('Lost reply'));
    const saving = workspace.editNote(command, context);
    command.EditNodes.mutations[0].AddNote.text = 'Changed';
    command.EditNodes.mutations[0].AddNote.transform.rect.x = 900;
    expect(await saving).toBe(false);
    const first = io.apply.mock.calls[0]![0];
    expect(first.command).toMatchObject({
      EditNodes: { mutations: [{ AddNote: { text: 'Original', transform: { rect: { x: 40 } } } }] },
    });
    expect(await workspace.editNote(note(), context)).toBe(false);
    io.read.mockResolvedValue({ ...doc, revision: 9 });
    await workspace.refresh();
    io.apply.mockResolvedValueOnce({
      ...doc,
      revision: 9,
      operationId: first.operationId,
      committedRevision: 3,
      replayed: true,
    });
    await workspace.retry();
    expect(io.apply.mock.calls[1]![0]).toBe(first);
    expect(first.expectedRevision).toBe(2);
    expect(workspace.getSnapshot().retryable).toBe(false);
  });

  it('serializes concurrent saves and refuses a draft made stale by a chrome refresh', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    let finish!: (value: Awaited<ReturnType<typeof applyBoardDocument>>) => void;
    io.apply.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const saving = workspace.editNote(note(), context);
    expect(await workspace.editNote(note(), context)).toBe(false);
    expect(await workspace.command('Undo')).toBe(false);
    expect(io.apply).toHaveBeenCalledTimes(1);
    finish({ ...doc, revision: 3, operationId: id, committedRevision: 3, replayed: false });
    expect(await saving).toBe(true);
    io.read.mockResolvedValue({ ...doc, revision: 4 });
    await workspace.refresh();
    expect(await workspace.editNote(note(), context)).toBe(false);
    expect(io.apply).toHaveBeenCalledTimes(1);
  });
});

it('resumes the exact checkpoint before its original command and releases a known first refusal', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new BoardCheckpointBlocked(id));
  await workspace.command('Undo');
  const payload = io.apply.mock.calls[0]![0];
  expect(workspace.getSnapshot().retryable).toBe(true);
  let release!: () => void;
  io.retryCheckpoint.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = () => resolve(null);
      }),
  );
  const retry = workspace.retry();
  await workspace.retry();
  expect(io.retryCheckpoint).toHaveBeenCalledExactlyOnceWith(id);
  expect(io.apply).toHaveBeenCalledTimes(1);
  io.apply.mockRejectedValueOnce(new BoardCommandRejected('revision'));
  release();
  await retry;
  expect(io.apply.mock.calls[1]).toEqual([payload]);
  expect(workspace.getSnapshot()).toMatchObject({ retryable: false, busy: false });
  expect(await workspace.command('Redo')).toBe(true);
});

it('never clears prior uncertainty when a later attempt waits behind a checkpoint', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new Error('Lost committed reply'));
  await workspace.command('Undo');
  const payload = io.apply.mock.calls[0]![0];
  io.apply.mockRejectedValueOnce(new BoardCheckpointBlocked(id));
  await workspace.retry();
  expect(io.apply.mock.calls[1]).toEqual([payload, true]);
  io.apply.mockRejectedValueOnce(new BoardRevisionConflict());
  await workspace.retry();
  expect(io.retryCheckpoint).toHaveBeenCalledExactlyOnceWith(id);
  expect(io.apply.mock.calls[2]).toEqual([payload, true]);
  expect(workspace.getSnapshot().retryable).toBe(true);
  expect(workspace.getSnapshot().error).toMatch(/ne peut pas être confirmé/);
});

it('keeps the dependency and exact command after checkpoint retry failure', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new BoardCheckpointBlocked(id));
  await workspace.command('Undo');
  io.retryCheckpoint.mockRejectedValueOnce(new Error('Checkpoint unavailable'));
  await workspace.retry();
  expect(io.apply).toHaveBeenCalledTimes(1);
  expect(workspace.getSnapshot()).toMatchObject({ retryable: true, busy: false });
  await workspace.retry();
  expect(io.retryCheckpoint.mock.calls).toEqual([[id], [id]]);
  expect(io.apply.mock.calls[1]).toEqual([io.apply.mock.calls[0]![0]]);
  expect(workspace.getSnapshot().retryable).toBe(false);
});

it('resumes a gesture checkpoint once before retrying the retained transformation', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {
    workspace.gestureResult({ active: false, document: null });
  });
  workspace.gestureError(retry, async () => {}, new BoardCheckpointBlocked(id));
  let release!: () => void;
  io.retryCheckpoint.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = () => resolve(null);
      }),
  );
  const waiting = workspace.retry();
  await workspace.retry();
  expect(io.retryCheckpoint).toHaveBeenCalledExactlyOnceWith(id);
  expect(retry).not.toHaveBeenCalled();
  release();
  await waiting;
  expect(retry).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot()).toMatchObject({ retryable: false, busy: false });
});

it('does not let a new pointer transport error replace the retained gesture and checkpoint', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {
    workspace.gestureResult({ active: false, document: null });
  });
  workspace.gestureError(retry, async () => {}, new BoardCheckpointBlocked(id));
  workspace.gestureError(null, async () => {});
  expect(workspace.getSnapshot().retryable).toBe(true);
  await workspace.retry();
  expect(io.retryCheckpoint).toHaveBeenCalledExactlyOnceWith(id);
  expect(retry).toHaveBeenCalledOnce();
});

it('keeps a running retry busy when a replacement pointer transport reports its own failure', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {
    workspace.gestureResult({ active: false, document: null });
  });
  workspace.gestureError(retry, async () => {}, new BoardCheckpointBlocked(id));
  const resumed = Promise.withResolvers<null>();
  io.retryCheckpoint.mockReturnValueOnce(resumed.promise);
  const pending = workspace.retry();
  workspace.gestureError(null, async () => {});
  const stillBusy = workspace.getSnapshot().busy;
  const extra = workspace.retry();
  const attempts = io.retryCheckpoint.mock.calls.length;
  resumed.resolve(null);
  await Promise.all([pending, extra]);
  expect(stillBusy).toBe(true);
  expect(attempts).toBe(1);
  expect(retry).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot()).toMatchObject({ busy: false, retryable: false });
});
it('accepts marquee selection without rewriting the document or its history and rejects stale answers', async () => {
  const { workspace } = fixture();
  await workspace.open(id);
  const before = workspace.getSnapshot().active;
  const selection = { boardId: id, revision: 2, selectedCount: 2, activeNodeId: null };
  workspace.gestureBusy();
  workspace.gestureResult({ active: false, document: null, selection });
  expect(workspace.getSnapshot().selection).toEqual(selection);
  expect(workspace.getSnapshot().active).toBe(before);
  expect(workspace.getSnapshot().busy).toBe(false);
  workspace.gestureResult({
    active: false,
    document: null,
    selection: { ...selection, revision: 1, selectedCount: 0 },
  });
  expect(workspace.getSnapshot().selection).toEqual(selection);
});
describe('document chrome lifecycle', () => {
  it('retires chrome scene ownership before departure I/O while blocking new writes', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    let release: (() => void) | undefined;
    io.leave.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    const closing = workspace.close();
    expect(workspace.getSnapshot().active).toBeNull();
    expect(workspace.getSnapshot().busy).toBe(true);
    expect(await workspace.command('Undo', id)).toBe(false);
    release?.();
    await closing;
    expect(workspace.getSnapshot().busy).toBe(false);
    await workspace.open(id);
    io.leave.mockRejectedValueOnce(new Error('Camera unavailable'));
    await workspace.close();
    expect(workspace.getSnapshot().active?.boardId).toBe(id);
    expect(workspace.getSnapshot().error).toBe('Camera unavailable');
  });
  it('reads current revision before a write and awaits native camera save before close', async () => {
    const { workspace, io } = fixture();
    await workspace.refresh();
    await workspace.open(id);
    await workspace.command({ Rename: { name: 'Été' } });
    expect(io.apply.mock.calls[0]![0].expectedRevision).toBe(2);
    await workspace.close();
    expect(io.leave).toHaveBeenCalledWith(id);
    expect(workspace.getSnapshot().active).toBeNull();
  });
  it('keeps the identical envelope after a lost reply, blocks duplicate writes and retries it', async () => {
    const { workspace, io } = fixture();
    io.apply.mockRejectedValueOnce(new Error('Lost response'));
    await workspace.open(id);
    expect(await workspace.command('Undo')).toBe(false);
    const first = io.apply.mock.calls[0]![0];
    expect(workspace.getSnapshot().retryable).toBe(true);
    expect(await workspace.command('Redo')).toBe(false);
    await workspace.close();
    expect(workspace.getSnapshot().active).not.toBeNull();
    await workspace.refresh();
    await workspace.retry();
    expect(io.apply.mock.calls[1]![0]).toBe(first);
    expect(workspace.getSnapshot().retryable).toBe(false);
  });
  it('preserves the current document when saving or opening fails and serializes requests', async () => {
    const { workspace, io } = fixture();
    await workspace.open(id);
    io.leave.mockRejectedValueOnce(new Error('Camera unavailable'));
    await workspace.open('d0000000-0000-4000-8000-000000000002');
    expect(workspace.getSnapshot().active?.boardId).toBe(id);
    expect(workspace.getSnapshot().error).toBe('Camera unavailable');
    let resolve!: (value: BoardDocumentStatus) => void;
    io.read.mockImplementationOnce(
      () =>
        new Promise((yes) => {
          resolve = yes;
        }),
    );
    const pending = workspace.open(id);
    await workspace.command('Undo');
    expect(io.apply).not.toHaveBeenCalled();
    resolve(doc);
    await pending;
  });
});

it('permits a fresh action after a known revision rejection', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new BoardRevisionConflict());
  await workspace.command('Undo');
  expect(workspace.getSnapshot().retryable).toBe(false);
  expect(await workspace.command('Undo')).toBe(true);
});

it('accepts native selection metadata only for the active document revision', async () => {
  const { workspace } = fixture();
  await workspace.open(id);
  workspace.acceptSelection({ boardId: id, revision: 2, selectedCount: 50_000, activeNodeId: null });
  expect(workspace.getSnapshot().selection?.selectedCount).toBe(50_000);
  workspace.acceptSelection({ boardId: id, revision: 1, selectedCount: 1, activeNodeId: null });
  expect(workspace.getSnapshot().selection?.selectedCount).toBe(50_000);
  await workspace.close();
  workspace.acceptSelection({ boardId: id, revision: 2, selectedCount: 1, activeNodeId: null });
  expect(workspace.getSnapshot().selection).toBeNull();
});

it('inspects the current board without discarding a gesture the native owner refuses to cancel', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {});
  const cancel = vi.fn<() => Promise<void>>(async () => {
    throw new Error('Retry the original gesture');
  });
  workspace.gestureError(retry, cancel);
  io.read.mockResolvedValueOnce({ ...doc, revision: 3 });
  await workspace.refresh();
  expect(cancel).toHaveBeenCalledOnce();
  expect(io.list).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot()).toMatchObject({
    active: { boardId: id, revision: 3 },
    retryable: true,
    busy: false,
  });
  expect(workspace.getSnapshot().error).not.toBeNull();
  expect(await workspace.command('Undo')).toBe(false);
  await workspace.close();
  expect(workspace.getSnapshot().active?.boardId).toBe(id);
  await workspace.retry();
  expect(retry).toHaveBeenCalledOnce();
  expect(io.apply).not.toHaveBeenCalled();
});

it('keeps the original gesture retry when inspection also fails', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {});
  workspace.gestureError(retry, async () => {
    throw new Error('Unknown outcome');
  });
  io.read.mockRejectedValueOnce(new Error('Catalogue unavailable'));
  await workspace.refresh();
  expect(io.read).toHaveBeenCalledTimes(2);
  expect(workspace.getSnapshot()).toMatchObject({ active: doc, retryable: true, busy: false });
  await workspace.retry();
  expect(retry).toHaveBeenCalledOnce();
});

it('accepts semantic gesture receipts and refreshes after cancelling a native-confirmed cancellable gesture', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  const retry = vi.fn<() => Promise<void>>(async () => {});
  const cancel = vi.fn<() => Promise<void>>(async () => {});
  workspace.gestureBusy();
  expect(await workspace.command('Undo')).toBe(false);
  workspace.gestureError(retry, cancel);
  expect(workspace.getSnapshot().retryable).toBe(true);
  await workspace.close();
  expect(workspace.getSnapshot().active?.boardId).toBe(id);
  await workspace.retry();
  expect(retry).toHaveBeenCalledOnce();
  await workspace.refresh();
  expect(cancel).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot().retryable).toBe(false);
  workspace.gestureResult({
    active: false,
    document: { ...doc, revision: 3, undoCount: 2, operationId: id, committedRevision: 3, replayed: false },
  });
  expect(workspace.getSnapshot().active?.revision).toBe(3);
  expect(workspace.getSnapshot().selection).toBeNull();
  expect(io.apply).not.toHaveBeenCalled();
});

it('serializes semantic size steps and retries the same identity after a lost native reply', async () => {
  const { io } = fixture();
  const resize = vi.fn<typeof resizeBoardSelection>();
  const scope = vi.fn<typeof readBoardSizeContext>(async () => ({
    boardId: id,
    revision: 2,
    scopeGeneration: 7,
  }));
  const cancel = vi.fn<typeof cancelBoardSize>(async () => {});
  const workspace = new BoardDocumentWorkspace({ ...io, sizeContext: scope, resize, cancelSize: cancel });
  await workspace.open(id);
  await workspace.resizeSelection('grow');
  expect(resize).not.toHaveBeenCalled();
  workspace.acceptSelection({ boardId: id, revision: 2, selectedCount: 50000, activeNodeId: null });
  resize.mockRejectedValueOnce(new Error('lost response'));
  await workspace.resizeSelection('grow');
  const request = resize.mock.calls[0]![0];
  expect(request.direction).toBe('grow');
  expect(workspace.getSnapshot().retryable).toBe(true);
  await workspace.resizeSelection('shrink');
  await workspace.close();
  expect(resize).toHaveBeenCalledOnce();
  expect(workspace.getSnapshot().active?.boardId).toBe(id);
  resize.mockResolvedValueOnce({
    active: false,
    selection: { boardId: id, revision: 3, selectedCount: 50000, activeNodeId: null },
    document: { ...doc, revision: 3, undoCount: 2, operationId: id, committedRevision: 3, replayed: true },
  });
  await workspace.retry();
  expect(resize.mock.calls[1]![0]).toBe(request);
  expect(workspace.getSnapshot().active?.revision).toBe(3);
  expect(workspace.getSnapshot().selection?.selectedCount).toBe(50000);
  expect(workspace.getSnapshot().retryable).toBe(false);
  workspace.acceptSelection({ boardId: id, revision: 3, selectedCount: 50000, activeNodeId: null });
  resize.mockRejectedValueOnce(new Error('lost again'));
  await workspace.resizeSelection('shrink');
  await workspace.refresh();
  expect(cancel).toHaveBeenCalledWith(resize.mock.calls[2]![0]);
  expect(workspace.getSnapshot().retryable).toBe(false);
});

it('captures a private command copy before reading the board revision', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  let release!: (value: BoardDocumentStatus) => void;
  io.read.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = resolve;
      }),
  );
  const command = { AppendAssets: { assets: [{ id, asset_id: id, location_key: id }] } };
  const writing = workspace.command(command);
  command.AppendAssets.assets[0]!.location_key = 'd0000000-0000-4000-8000-000000000002';
  command.AppendAssets.assets.length = 0;
  release(doc);
  await writing;
  expect(io.apply.mock.calls[0]![0].command).toEqual({
    AppendAssets: { assets: [{ id, asset_id: id, location_key: id }] },
  });
});

it('keeps an uncertain envelope after receipt expiry conflicts and refreshes without rebasing it', async () => {
  const { workspace, io } = fixture();
  await workspace.open(id);
  io.apply.mockRejectedValueOnce(new Error('Lost committed reply'));
  await workspace.command('Undo');
  const first = io.apply.mock.calls[0]![0];
  io.apply.mockRejectedValueOnce(new BoardRevisionConflict());
  await workspace.retry();
  expect(workspace.getSnapshot().retryable).toBe(true);
  expect(workspace.getSnapshot().error).toMatch(/ne peut pas être confirmé/);
  io.read.mockResolvedValueOnce({ ...doc, revision: 600 });
  await workspace.refresh();
  expect(workspace.getSnapshot().error).toMatch(/ne peut pas être confirmé/);
  expect(await workspace.command('Redo')).toBe(false);
  await workspace.retry();
  expect(io.apply.mock.calls).toHaveLength(3);
  expect(io.apply.mock.calls[1]![0]).toBe(first);
  expect(io.apply.mock.calls[2]![0]).toBe(first);
  expect(first.expectedRevision).toBe(2);
});

it.each(['capacity', 'sourceUnavailable', 'sourceChanged', 'invalidRequest'] as const)(
  'clears a certain first-attempt %s rejection but keeps the source selection untouched',
  async (reason) => {
    const { workspace, io } = fixture();
    const source = { kind: 'library' as const, rootId: id, locationIds: [id] };
    io.apply.mockRejectedValueOnce(new BoardCommandRejected(reason));
    expect(await workspace.command({ AppendSourceSelection: { source } }, id)).toBe(false);
    expect(workspace.getSnapshot().retryable).toBe(false);
    expect(source.locationIds).toEqual([id]);
    expect(await workspace.command({ AppendSourceSelection: { source } }, id)).toBe(true);
  },
);
it('retains all captured query identities and nested view values through a delayed read and lost reply', async () => {
  const { workspace, io } = fixture();
  let release!: (value: BoardDocumentStatus) => void;
  io.read.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = resolve;
      }),
  );
  const source = {
    kind: 'query' as const,
    queryId: id,
    expectedRevision: 4,
    filter: { minimumRating: 2, favoriteOnly: false, label: null },
    sort: { field: 'name' as const, direction: 'asc' as const },
    itemIds: Array.from(
      { length: 5_001 },
      (_, i) => `d0000000-0000-4000-8000-${String(i + 1).padStart(12, '0')}`,
    ),
  };
  const expected = structuredClone(source);
  io.apply.mockRejectedValueOnce(new Error('Lost reply'));
  const writing = workspace.command({ AppendSourceSelection: { source } }, id);
  source.itemIds.length = 0;
  source.expectedRevision = 99;
  source.filter.minimumRating = 5;
  release(doc);
  await writing;
  const first = io.apply.mock.calls[0]![0];
  expect(first.command).toEqual({ AppendSourceSelection: { source: expected } });
  await workspace.refresh();
  expect(workspace.getSnapshot().active?.boardId).toBe(id);
  await workspace.retry();
  expect(io.apply.mock.calls[1]![0]).toBe(first);
});
