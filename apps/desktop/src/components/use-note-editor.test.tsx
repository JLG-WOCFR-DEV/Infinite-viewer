// @vitest-environment jsdom
import { act, useEffect, useSyncExternalStore } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { beforeEach, afterEach, afterAll, expect, it, vi } from 'vitest';
import { BoardDocumentWorkspace } from '../board-document-workspace';
import { useNoteEditor } from './use-note-editor';
import type { NoteEditorSession } from './board-note-editor-model';
import type { leaveBoardDocument } from '../services/board-document-service';

// Release the workspace's real I/O imports so later hook tests can install their own mocks.
afterAll(() => vi.resetModules());

const id = 'd0000000-0000-4000-8000-000000000001';
const doc = {
  boardId: id,
  name: 'Fixture',
  revision: 2,
  deleted: false,
  nodeCount: 1,
  undoCount: 1,
  redoCount: 0,
};
const session: NoteEditorSession = { ...doc, mode: 'edit', nodeId: id, text: 'Enregistré', transform: null };
let workspace: BoardDocumentWorkspace, container: HTMLDivElement, root: Root;
let current: ReturnType<typeof useNoteEditor>;
let close: ReturnType<typeof vi.fn<() => void>>;
let leave: ReturnType<typeof vi.fn<typeof leaveBoardDocument>>;
function Surface() {
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot);
  const editor = useNoteEditor({ session, workspace, snapshot, onClose: close });
  useEffect(() => {
    current = editor;
  }, [editor]);
  const { confirmingDiscard, keepDraftButton, field, draft } = editor;
  return confirmingDiscard ? (
    <button ref={keepDraftButton}>Continuer</button>
  ) : (
    <textarea ref={field} value={draft} readOnly />
  );
}
beforeEach(async () => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  close = vi.fn<() => void>();
  leave = vi.fn<typeof leaveBoardDocument>(async () => {});
  workspace = new BoardDocumentWorkspace({
    read: async () => doc,
    list: async () => ({ documents: [doc], nextAfterId: null }),
    apply: async () => {
      throw new Error('unexpected mutation');
    },
    uuid: () => id,
    leave,
  });
  await workspace.open(id);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  await act(async () => root.render(<Surface />));
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.unstubAllGlobals();
});
it('keeps typed text and restores field focus when dismissal is cancelled', async () => {
  await act(async () => current.setDraft('Brouillon 🙂'));
  await act(async () => current.requestClose());
  expect(current.confirmingDiscard).toBe(true);
  expect(document.activeElement).toBe(current.keepDraftButton.current);
  expect(close).not.toHaveBeenCalled();
  await act(async () => current.requestClose());
  expect(current.draft).toBe('Brouillon 🙂');
  expect(document.activeElement).toBe(current.field.current);
  await act(async () => current.requestClose());
  await act(async () => current.settleDiscard(true));
  expect(close).toHaveBeenCalledOnce();
});
it('closes an unchanged editor directly', async () => {
  await act(async () => current.requestClose());
  expect(close).toHaveBeenCalledOnce();
  expect(current.confirmingDiscard).toBe(false);
});
it('does not dismiss an editor when accepted work starts before React renders its busy state', async () => {
  await act(async () => {
    workspace.gestureBusy();
    current.requestClose();
  });
  expect(close).not.toHaveBeenCalled();
  expect(current.confirmingDiscard).toBe(false);
});
it('closing an uncertain editor keeps the original operation and the navigation barrier', async () => {
  await act(async () => current.setDraft('Texte déjà confié à la mutation'));
  await act(async () => {
    await workspace.editNote({ EditNodes: { mutations: [{ SetNote: { id, text: current.draft } }] } }, doc);
  });
  expect(current.uncertain).toBe(true);
  await act(async () => current.requestClose());
  expect(close).toHaveBeenCalledOnce();
  expect(current.confirmingDiscard).toBe(false);
  await workspace.close();
  expect(leave).not.toHaveBeenCalled();
  expect(workspace.getSnapshot().retryable).toBe(true);
});
it('waits for the editor decision before a document departure and releases only that approved request', async () => {
  await act(async () => current.setDraft('Brouillon'));
  let leaving: Promise<void>;
  await act(async () => {
    leaving = workspace.close();
  });
  expect(leave).not.toHaveBeenCalled();
  await act(async () => current.settleDiscard(false));
  await leaving!;
  expect(workspace.getSnapshot().active).toEqual(doc);
  await act(async () => {
    leaving = workspace.close();
  });
  await act(async () => current.settleDiscard(true));
  await leaving!;
  expect(leave).toHaveBeenCalledExactlyOnceWith(id);
  expect(workspace.getSnapshot().active).toBeNull();
});
it('cancels a pending departure when its editor unmounts without approval', async () => {
  await act(async () => current.setDraft('Brouillon'));
  let leaving: Promise<void>;
  await act(async () => {
    leaving = workspace.close();
  });
  await act(async () => root.unmount());
  await leaving!;
  expect(leave).not.toHaveBeenCalled();
  expect(workspace.getSnapshot().active).toEqual(doc);
  root = createRoot(container);
});
