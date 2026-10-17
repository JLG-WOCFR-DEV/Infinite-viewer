import { BoardNoteTextSchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { useEffect, useEffectEvent, useRef, useState, type FormEvent } from 'react';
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
  const [confirmingDiscard, setConfirmingDiscard] = useState(false);
  const decision = useRef<ReturnType<typeof Promise.withResolvers<boolean>> | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const keepDraftButton = useRef<HTMLButtonElement>(null);
  const valid = Schema.is(BoardNoteTextSchema)(draft);
  const busy = snapshot.busy || reloading;
  const uncertain = snapshot.retryable;
  useEffect(() => {
    if (confirmingDiscard) keepDraftButton.current?.focus();
    else if (!busy && !uncertain) field.current?.focus();
  }, [busy, uncertain, confirmingDiscard]);
  const changed = base.mode === 'create' || draft !== base.text;
  const requestDeparture = () => {
    const current = workspace.getSnapshot();
    if (current.busy || reloading || decision.current) return Promise.resolve(false);
    // An uncertain write already owns the exact text; closing this editor preserves
    // the workspace retry and its navigation barrier. It does not discard a write.
    if (current.retryable || draft === base.text) {
      onClose();
      return Promise.resolve(true);
    }
    decision.current = Promise.withResolvers<boolean>();
    setConfirmingDiscard(true);
    return decision.current.promise;
  };
  const confirmDeparture = useEffectEvent(requestDeparture);
  useEffect(() => workspace.protectDraft(() => confirmDeparture()), [workspace]);
  useEffect(
    () => () => {
      decision.current?.resolve(false);
      decision.current = null;
    },
    [],
  );
  const settleDiscard = (discard: boolean) => {
    const pending = decision.current;
    if (!pending) return;
    decision.current = null;
    setConfirmingDiscard(false);
    if (discard) onClose();
    pending.resolve(discard);
  };
  const requestClose = () => {
    if (confirmingDiscard) settleDiscard(false);
    else void requestDeparture();
  };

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
  return {
    base,
    draft,
    setDraft,
    error,
    field,
    valid,
    busy,
    uncertain,
    changed,
    save,
    retry,
    reload,
    confirmingDiscard,
    keepDraftButton,
    requestClose,
    settleDiscard,
  };
}
