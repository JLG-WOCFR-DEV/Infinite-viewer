import type { BoardNoteCommand, BoardNotePlacement } from '@infinite-viewer/contracts';
import type { BoardDocumentWorkspace } from '../board-document-workspace';
import { readBoardNote, readBoardNotePlacement } from '../services/board-document-service';

interface NoteIdentity {
  readonly boardId: string;
  readonly revision: number;
  readonly nodeId: string;
  readonly text: string;
}
export type NoteEditorSession = NoteIdentity &
  (
    | { readonly mode: 'create'; readonly transform: BoardNotePlacement['transform'] }
    | { readonly mode: 'edit'; readonly transform: null }
  );

export function noteEditorCommand(base: NoteEditorSession, text: string): BoardNoteCommand {
  const mutation =
    base.mode === 'create'
      ? { AddNote: { id: base.nodeId, text, parent: null, transform: base.transform } }
      : { SetNote: { id: base.nodeId, text } };
  return { EditNodes: { mutations: [mutation] } };
}

/** Called only after an explicit reload action; a creation draft retains its text. */
export async function reloadNoteEditor(
  base: NoteEditorSession,
  draft: string,
  workspace: BoardDocumentWorkspace,
): Promise<{ base: NoteEditorSession; draft: string }> {
  await workspace.refresh();
  const current = workspace.getSnapshot();
  const doc = current.active;
  if (current.error || !doc || doc.boardId !== base.boardId)
    throw new Error('Le moodboard n’a pas pu être actualisé. Le brouillon est conservé.');
  if (base.mode === 'create') {
    const placement = await readBoardNotePlacement(doc);
    return { base: { ...base, ...placement }, draft };
  }
  const note = await readBoardNote({ boardId: doc.boardId, revision: doc.revision, nodeId: base.nodeId });
  if (note.text === null) throw new Error('Cette note n’est plus disponible. Le brouillon est conservé.');
  return { base: { ...base, revision: note.revision, text: note.text }, draft: note.text };
}

export function noteEditorReturnFocus(trigger: HTMLButtonElement | null, fallback: HTMLButtonElement | null) {
  if (trigger && !trigger.disabled) return trigger;
  if (fallback && !fallback.disabled) return fallback;
  return document.getElementById('board-operation-retry');
}
