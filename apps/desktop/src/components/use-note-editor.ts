import { BoardNoteTextSchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { BoardDocumentWorkspace, BoardWorkspaceSnapshot } from '../board-document-workspace';
import { noteEditorCommand, reloadNoteEditor, type NoteEditorSession } from './board-note-editor-model';

interface Options {
  readonly session: NoteEditorSession;
  readonly workspace: BoardDocumentWorkspace;
  readonly snapshot: BoardWorkspaceSnapshot;
  readonly onClose: () => void;
}
export function useNoteEditor({ session, workspace, snapshot, onClose }: Options) {
  const [base, setBase] = useState(session);
  const [draft, setDraft] = useState(session.text);
  const [error, setError] = useState<string | null>(null);
  const [reloading, setReloading] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const valid = Schema.is(BoardNoteTextSchema)(draft);
  const busy = snapshot.busy || reloading;
  const uncertain = snapshot.retryable;
  useEffect(() => {
    if (!busy && !uncertain) field.current?.focus();
  }, [busy, uncertain]);
  const changed = base.mode === 'create' || draft !== base.text;

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || uncertain || !valid || !changed) return;
    const saved = await workspace.editNote(noteEditorCommand(base, draft), base);
    if (saved) onClose();
    else setError(workspace.getSnapshot().error ?? 'La note n’a pas pu être enregistrée.');
  };
  const retry = async () => {
    await workspace.retry();
    const current = workspace.getSnapshot();
    if (!current.retryable && !current.error) onClose();
    else setError(current.error ?? 'L’enregistrement reste à confirmer.');
  };
  const reload = async () => {
    if (busy || uncertain) return;
    setReloading(true);
    try {
      const refreshed = await reloadNoteEditor(base, draft, workspace);
      setBase(refreshed.base);
      setDraft(refreshed.draft);
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'La note est indisponible.');
    } finally {
      setReloading(false);
    }
  };
  return { base, draft, setDraft, error, field, valid, busy, uncertain, changed, save, retry, reload };
}
