// @vitest-environment jsdom
import { act, createElement, useEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { BoardCameraPublication } from '@infinite-viewer/contracts';
import { useBoardDocuments } from './use-board-documents';
import {
  readBoardCameraPublication,
  subscribeBoardCameraPublication,
} from '../services/board-publication-service';
import {
  boardDocumentsAvailable,
  listBoardDocuments,
  readBoardDocument,
} from '../services/board-document-service';
vi.mock('../services/board-publication-service', () => ({
  readBoardCameraPublication: vi.fn<typeof readBoardCameraPublication>(),
  subscribeBoardCameraPublication: vi.fn<typeof subscribeBoardCameraPublication>(),
}));
vi.mock('../services/board-document-service', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../services/board-document-service')>()),
  boardDocumentsAvailable: vi.fn<typeof boardDocumentsAvailable>(),
  listBoardDocuments: vi.fn<typeof listBoardDocuments>(),
  readBoardDocument: vi.fn<typeof readBoardDocument>(),
}));
const id = 'd0000000-0000-4000-8000-000000000001';
const doc = {
  boardId: id,
  name: 'Fixture',
  revision: 2,
  deleted: false,
  nodeCount: 3,
  undoCount: 1,
  redoCount: 0,
};
const notice = (revision: number): BoardCameraPublication => ({
  boardId: id,
  previousRevision: revision - 1,
  revision,
  selection: null,
});
let root: Root, container: HTMLDivElement;
let current: ReturnType<typeof useBoardDocuments>;
let listener: (notice: BoardCameraPublication) => void;
let stop: ReturnType<typeof vi.fn<() => void>>;
function Surface() {
  const result = useBoardDocuments();
  useEffect(() => {
    current = result;
  }, [result]);
  return <span>{result.snapshot.active?.revision}</span>;
}
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  stop = vi.fn<() => void>();
  vi.mocked(boardDocumentsAvailable).mockReturnValue(true);
  vi.mocked(listBoardDocuments).mockResolvedValue({ documents: [doc], nextAfterId: null });
  vi.mocked(readBoardDocument).mockResolvedValue(doc);
  vi.mocked(readBoardCameraPublication).mockResolvedValue(null);
  vi.mocked(subscribeBoardCameraPublication).mockImplementation((callback) => {
    listener = callback;
    return Promise.resolve(stop);
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.unstubAllGlobals();
});
it('subscribes before reading and ignores an older initial snapshot after a live event', async () => {
  const initial = Promise.withResolvers<BoardCameraPublication | null>();
  vi.mocked(readBoardCameraPublication).mockReturnValue(initial.promise);
  await act(async () => root.render(createElement(Surface)));
  expect(subscribeBoardCameraPublication).toHaveBeenCalledBefore(vi.mocked(readBoardCameraPublication));
  await act(async () => current.workspace.open(id));
  await act(async () => listener(notice(3)));
  await act(async () => initial.resolve(notice(2)));
  expect(container.textContent).toBe('3');
});
it('unsubscribes late setup without reading or accepting events after unmount', async () => {
  const setup = Promise.withResolvers<() => void>();
  vi.mocked(subscribeBoardCameraPublication).mockImplementation((callback) => {
    listener = callback;
    return setup.promise;
  });
  await act(async () => root.render(createElement(Surface)));
  await act(async () => root.unmount());
  await act(async () => setup.resolve(stop));
  listener(notice(3));
  expect(stop).toHaveBeenCalledOnce();
  expect(readBoardCameraPublication).not.toHaveBeenCalled();
  expect(current.workspace.getSnapshot().active).toBeNull();
  root = createRoot(container);
});
it('keeps the listener useful after an initial snapshot failure and releases it on unmount', async () => {
  vi.mocked(readBoardCameraPublication).mockRejectedValue(new Error('unavailable'));
  await act(async () => root.render(createElement(Surface)));
  expect(current.workspace.getSnapshot().error).toContain('synchronisation');
  await act(async () => current.workspace.open(id));
  await act(async () => listener(notice(3)));
  expect(container.textContent).toBe('3');
  await act(async () => root.unmount());
  expect(stop).toHaveBeenCalledOnce();
  root = createRoot(container);
});
it('does not report an obsolete initial read failure after a valid live publication', async () => {
  const initial = Promise.withResolvers<BoardCameraPublication | null>();
  vi.mocked(readBoardCameraPublication).mockReturnValue(initial.promise);
  await act(async () => root.render(createElement(Surface)));
  await act(async () => current.workspace.open(id));
  await act(async () => listener(notice(3)));
  await act(async () => initial.reject(new Error('late failure')));
  expect(current.workspace.getSnapshot()).toMatchObject({ active: { revision: 3 }, error: null });
});

it('keeps scene and input context identity stable through an equal-revision session projection', async () => {
  await act(async () => root.render(createElement(Surface)));
  await act(async () => current.workspace.open(id));
  const context = current.context;
  const installation = { boardId: id, installationId: 'd0000000-0000-4000-8000-000000000002' };
  current.workspace.setSessionInstallation(installation);
  const commit = current.workspace.prepareSessionRefresh(installation)!;
  await act(async () => {
    expect(
      commit({
        identity: installation,
        status: {
          sequence: '1',
          current: { ...installation, modified: false },
          state: 'saved',
          attempt: { phase: 'idle', target: null },
          failure: null,
          action: null,
        },
        document: { ...doc },
        selection: { boardId: id, revision: 2, selectedCount: 1, activeNodeId: null },
      }),
    ).toBe(true);
  });
  expect(current.snapshot.selection?.selectedCount).toBe(1);
  expect(current.context).toBe(context);
  await act(async () => listener(notice(3)));
  expect(current.context).not.toBe(context);
  expect(current.context).toEqual({ boardId: id, revision: 3 });
});
