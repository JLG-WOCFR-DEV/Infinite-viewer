import { Button } from '@base-ui/react/button';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef, useState, type RefObject } from 'react';
import { StickyNote, SquarePen } from 'lucide-react';
import type { BoardDocumentWorkspace, BoardWorkspaceSnapshot } from '../board-document-workspace';
import { readBoardNotePlacement } from '../services/board-document-service';
import { BoardNoteEditor } from './board-note-editor';
import type { NoteEditorSession } from './board-note-editor-model';
import { useSelectedBoardNote } from './use-selected-board-note';
import { noteEditorStyles as styles } from './board-note-editor.stylex';

interface Props {
  readonly workspace: BoardDocumentWorkspace;
  readonly snapshot: BoardWorkspaceSnapshot;
  readonly returnFocus: RefObject<HTMLButtonElement | null>;
}
export function BoardNotes({ workspace, snapshot, returnFocus }: Props) {
  const doc = snapshot.active;
  const { selectionCurrent, note, readFailed, reread } = useSelectedBoardNote(snapshot);
  const [session, setSession] = useState<NoteEditorSession | null>(null);
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const newTrigger = useRef<HTMLButtonElement>(null);
  const editTrigger = useRef<HTMLButtonElement>(null);
  const container = useRef<HTMLSpanElement>(null);
  const intent = useRef(0);
  useEffect(
    () => () => {
      intent.current += 1;
    },
    [],
  );
  const editable = note !== null && note.text !== null;
  const busy = snapshot.busy || snapshot.retryable || opening || !selectionCurrent;
  const create = async () => {
    if (!doc || busy) return;
    const captured = { boardId: doc.boardId, revision: doc.revision };
    const request = ++intent.current;
    setOpening(true);
    setError(null);
    try {
      const placement = await readBoardNotePlacement(captured);
      const active = workspace.getSnapshot().active;
      if (intent.current !== request) return;
      if (!active || active.boardId !== captured.boardId || active.revision !== captured.revision)
        throw new Error('Le moodboard a changé. Réessayez d’ajouter la note.');
      setSession({ mode: 'create', ...placement, nodeId: crypto.randomUUID(), text: '' });
    } catch (cause) {
      if (intent.current === request)
        setError(cause instanceof Error ? cause.message : 'Placement indisponible.');
    } finally {
      if (intent.current === request) setOpening(false);
    }
  };
  return (
    <>
      <Button
        ref={newTrigger}
        data-testid="board-note-create"
        aria-label="Nouvelle note"
        title="Nouvelle note"
        onClick={() => void create()}
        disabled={busy}
        {...stylex.props(styles.button)}
      >
        <StickyNote size={16} aria-hidden="true" />
      </Button>
      <Button
        ref={editTrigger}
        data-testid="board-note-edit"
        disabled={busy || !editable}
        aria-label="Modifier la note sélectionnée"
        title={editable ? 'Modifier la note sélectionnée' : 'Sélectionnez une note pour la modifier'}
        onClick={() => {
          if (note && note.text !== null)
            setSession({ mode: 'edit', ...note, text: note.text, transform: null });
        }}
        {...stylex.props(styles.button)}
      >
        <SquarePen size={16} aria-hidden="true" />
      </Button>
      {readFailed ? (
        <Button
          data-testid="board-note-read-retry"
          onClick={reread}
          disabled={busy}
          {...stylex.props(styles.button)}
        >
          Relire la note
        </Button>
      ) : null}
      {error ? (
        <span role="alert" {...stylex.props(styles.error)}>
          {error}
        </span>
      ) : null}
      <span ref={container} />
      {session ? (
        <BoardNoteEditor
          session={session}
          workspace={workspace}
          snapshot={snapshot}
          container={container}
          trigger={session.mode === 'create' ? newTrigger : editTrigger}
          returnFocus={returnFocus}
          onClose={() => setSession(null)}
        />
      ) : null}
    </>
  );
}
