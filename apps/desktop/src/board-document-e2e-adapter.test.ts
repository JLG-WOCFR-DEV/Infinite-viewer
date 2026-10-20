import { expect, it, vi } from 'vitest';
import { installBoardDocumentFixture } from './board-document-e2e-adapter';
import { installBoardDocumentE2EAdapter } from './services/board-document-service';
import type { installBoardSelectionE2EAdapter } from './services/viewport-service';
import type { installBoardSizeE2EAdapter } from './services/board-size-service';
import type { installBoardGestureFixture } from './board-gesture-e2e-adapter';

// This file replaces imports that other unit tests can already have loaded.
vi.hoisted(() => vi.resetModules());
vi.mock('./services/board-document-service', () => ({
  installBoardDocumentE2EAdapter: vi.fn<typeof installBoardDocumentE2EAdapter>(),
}));
vi.mock('./services/viewport-service', () => ({
  installBoardSelectionE2EAdapter: vi.fn<typeof installBoardSelectionE2EAdapter>(),
}));
vi.mock('./services/board-size-service', () => ({
  installBoardSizeE2EAdapter: vi.fn<typeof installBoardSizeE2EAdapter>(),
}));
vi.mock('./board-gesture-e2e-adapter', () => ({
  installBoardGestureFixture: () => ({
    setAnswer: vi.fn<ReturnType<typeof installBoardGestureFixture>['setAnswer']>(),
    readRequests: vi.fn<ReturnType<typeof installBoardGestureFixture>['readRequests']>(),
  }),
}));

it('refuses unknown note identities without changing document counters or keeping a receipt', async () => {
  const fixture = installBoardDocumentFixture();
  const adapter = vi.mocked(installBoardDocumentE2EAdapter).mock.calls.at(-1)![0];
  const id = 'd0000000-0000-4000-8000-000000000001';
  const doc = {
    boardId: id,
    name: 'Test',
    revision: 2,
    deleted: false,
    nodeCount: 1,
    undoCount: 1,
    redoCount: 0,
  };
  fixture.setDocuments([doc]);
  const payload = {
    boardId: id,
    operationId: id,
    expectedRevision: 2,
    command: { EditNodes: { mutations: [{ SetNote: { id, text: 'Note' } }] } },
  };
  const refused = () =>
    expect(adapter.invoke('library_board_apply', { payload })).rejects.toEqual({
      kind: 'rejected',
      boardId: id,
      operationId: id,
      reason: 'invalidRequest',
    });
  await refused();
  await refused();
  expect(await adapter.invoke('library_board_read', { boardId: id })).toEqual(doc);
});

it('stores note text across undo, redo and an identical retry after a lost committed reply', async () => {
  const fixture = installBoardDocumentFixture();
  const adapter = vi.mocked(installBoardDocumentE2EAdapter).mock.calls.at(-1)![0];
  const boardId = 'd0000000-0000-4000-8000-000000000001';
  const nodeId = 'd0000000-0000-4000-8000-000000000002';
  fixture.setDocuments([
    { boardId, name: 'Test', revision: 0, deleted: false, nodeCount: 0, undoCount: 0, redoCount: 0 },
  ]);
  const payload = {
    boardId,
    expectedRevision: 0,
    operationId: crypto.randomUUID(),
    command: {
      EditNodes: {
        mutations: [
          {
            AddNote: {
              id: nodeId,
              text: '  中文\n🙂  ',
              parent: null,
              transform: { rect: { x: 0, y: 0, width: 320, height: 220 }, rotation_degrees: 0, crop: null },
            },
          },
        ],
      },
    },
  };
  fixture.setNoteOutcome('lostReply');
  await expect(adapter.invoke('library_board_apply', { payload })).rejects.toThrow(/lost/);
  expect(fixture.readNotes(boardId)).toEqual([[nodeId, '  中文\n🙂  ']]);
  expect(await adapter.invoke('library_board_apply', { payload })).toMatchObject({
    nodeCount: 1,
    revision: 1,
    replayed: true,
  });
  await adapter.invoke('library_board_apply', {
    payload: { boardId, expectedRevision: 1, operationId: crypto.randomUUID(), command: 'Undo' },
  });
  expect(fixture.readNotes(boardId)).toEqual([]);
  await adapter.invoke('library_board_apply', {
    payload: { boardId, expectedRevision: 2, operationId: crypto.randomUUID(), command: 'Redo' },
  });
  expect(fixture.readNotes(boardId)).toEqual([[nodeId, '  中文\n🙂  ']]);
  await expect(adapter.invoke('library_board_note_read', { boardId, revision: 2, nodeId })).rejects.toThrow(
    /revision/,
  );
  expect(await adapter.invoke('library_board_note_read', { boardId, revision: 3, nodeId })).toMatchObject({
    text: '  中文\n🙂  ',
  });
});
