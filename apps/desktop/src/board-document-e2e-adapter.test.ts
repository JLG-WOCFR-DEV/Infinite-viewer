import { expect, it, vi } from 'vitest';
import { installBoardDocumentFixture } from './board-document-e2e-adapter';
import { installBoardDocumentE2EAdapter } from './services/board-document-service';
import type { installBoardSelectionE2EAdapter } from './services/viewport-service';
import type { installBoardSizeE2EAdapter } from './services/board-size-service';
import type { installBoardGestureFixture } from './board-gesture-e2e-adapter';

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

it('never acknowledges unimplemented note storage or changes counters in the document-only fixture', async () => {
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
