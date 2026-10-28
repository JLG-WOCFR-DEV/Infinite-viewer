import { Button } from '@base-ui/react/button';
import { Input } from '@base-ui/react/input';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { PanelsTopLeft, Plus, RefreshCw, Undo2, Redo2, ArrowLeft, Scan, Minus, Focus } from 'lucide-react';
import { useState, useRef, useEffect, useEffectEvent, type FormEvent, type ReactNode } from 'react';
import { boardShortcut } from '../board-shortcuts-model';
import { eventBlocksEditableShortcut } from '../keyboard-shortcuts';
import type { BoardDocumentWorkspace, BoardWorkspaceSnapshot } from '../board-document-workspace';
import { fitViewportBoard } from '../services/viewport-service';
import { useNoteTextNotice } from '../hooks/use-note-text-notice';
import { BoardNotes } from './board-notes';
import { librarySidebarStyles as nav } from './library-sidebar.stylex';

const styles = stylex.create({
  active: { boxShadow: `inset 0 0 0 1px ${viewerTokens.accentInk}` },
  heading: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 },
  actions: { display: 'flex', alignItems: 'center', gap: 4 },
  sizeControls: {
    display: 'flex',
    flexShrink: 0,
    alignItems: 'center',
    gap: 4,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    borderStyle: 'none',
    minInlineSize: 0,
  },
  list: { maxHeight: 240, overflowY: 'auto' },
  row: { display: 'flex', gap: 4, minWidth: 0 },
  name: { flex: 1, overflow: 'hidden', whiteSpace: 'nowrap', textOverflow: 'ellipsis' },
  button: {
    flexShrink: 0,
    minHeight: 32,
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    padding: '0 8px',
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    font: 'inherit',
    cursor: 'pointer',
    ':hover': { color: viewerTokens.text, backgroundColor: viewerTokens.surfaceRaised },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
    ':disabled': { opacity: 0.45, cursor: 'default' },
  },
  toolbar: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    minHeight: 0,
    height: '100%',
    boxSizing: 'border-box',
    padding: '0 12px',
    color: viewerTokens.text,
    backgroundColor: viewerTokens.chrome,
    borderBottom: `1px solid ${viewerTokens.border}`,
  },
  title: {
    flex: 1,
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    fontSize: viewerTokens.fontSizeBody,
    fontWeight: 600,
  },
  count: {
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontVariantNumeric: 'tabular-nums',
  },
  form: { display: 'grid', gap: 8, marginTop: 8 },
  input: {
    minWidth: 0,
    width: '100%',
    boxSizing: 'border-box',
    minHeight: 32,
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    font: 'inherit',
    padding: '0 8px',
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
  },
  error: {
    margin: '8px 0 0',
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.5,
    color: viewerTokens.danger,
  },
  empty: {
    margin: '4px 0 8px',
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.5,
    color: viewerTokens.textMuted,
  },
});
interface Props {
  readonly available?: boolean;
  readonly workspace: BoardDocumentWorkspace;
  readonly snapshot: BoardWorkspaceSnapshot;
  readonly selectionCount: number;
  readonly canAdd: boolean;
  readonly onAdd: (boardId: string) => void;
  readonly disabled: boolean;
}
export function BoardDocuments({
  workspace,
  snapshot,
  selectionCount,
  canAdd,
  onAdd,
  disabled,
  available = true,
}: Props) {
  const [editing, setEditing] = useState<'new' | 'rename' | null>(null);
  const busy = snapshot.busy || snapshot.retryable || disabled || !available;
  return (
    <section
      data-testid="board-documents"
      {...stylex.props(nav.section)}
      aria-label="Moodboards"
      aria-busy={snapshot.busy}
    >
      <div {...stylex.props(styles.heading)}>
        <p {...stylex.props(nav.sectionLabel)}>Moodboards</p>
        <div {...stylex.props(styles.actions)}>
          <Button
            data-testid="board-refresh"
            {...stylex.props(styles.button)}
            aria-label="Actualiser les moodboards"
            disabled={snapshot.busy || disabled || !available}
            onClick={() => void workspace.refresh()}
          >
            <RefreshCw size={13} aria-hidden="true" />
          </Button>
          <Button
            data-testid="board-create"
            {...stylex.props(styles.button)}
            aria-label="Créer un moodboard"
            disabled={busy}
            onClick={() => {
              setEditing('new');
            }}
          >
            <Plus size={14} aria-hidden="true" />
          </Button>
        </div>
      </div>
      {!available ? <p {...stylex.props(styles.empty)}>Disponibles dans l’application desktop.</p> : null}
      {snapshot.loaded && snapshot.documents.length === 0 && !snapshot.error ? (
        <p {...stylex.props(styles.empty)}>Composez des images de plusieurs dossiers.</p>
      ) : null}
      <BoardDocumentRows
        snapshot={snapshot}
        workspace={workspace}
        busy={busy}
        selectionCount={selectionCount}
        canAdd={canAdd}
        onAdd={onAdd}
      />
      {snapshot.next ? (
        <Button {...stylex.props(styles.button)} disabled={busy} onClick={() => void workspace.refresh(true)}>
          Voir la suite
        </Button>
      ) : null}
      {snapshot.active ? (
        <Button
          data-testid="board-rename"
          {...stylex.props(styles.button)}
          disabled={busy}
          onClick={() => {
            setEditing('rename');
          }}
        >
          Renommer
        </Button>
      ) : null}
      {editing ? (
        <BoardNameEditor
          key={`${editing}:${snapshot.active?.boardId ?? ''}`}
          editing={editing}
          initialName={editing === 'rename' ? (snapshot.active?.name ?? '') : ''}
          workspace={workspace}
          busy={busy}
          saving={snapshot.busy}
          onDone={() => setEditing(null)}
        />
      ) : null}
      {snapshot.error ? (
        <p role="alert" {...stylex.props(styles.error)}>
          {snapshot.error}
        </p>
      ) : null}
      {snapshot.retryable ? (
        <Button
          data-testid="board-retry"
          id="board-operation-retry"
          {...stylex.props(styles.button)}
          disabled={snapshot.busy}
          onClick={() => void workspace.retry()}
        >
          Réessayer l’enregistrement
        </Button>
      ) : null}
    </section>
  );
}
type RowsProps = Pick<Props, 'snapshot' | 'workspace' | 'selectionCount' | 'canAdd' | 'onAdd'> & {
  readonly busy: boolean;
};
function BoardDocumentRows({ snapshot, workspace, busy, selectionCount, canAdd, onAdd }: RowsProps) {
  return (
    <div {...stylex.props(nav.navList, styles.list)}>
      {snapshot.documents.map((doc) => (
        <div key={doc.boardId} {...stylex.props(styles.row)}>
          <Button
            data-testid={`board-open-${doc.boardId}`}
            aria-current={snapshot.active?.boardId === doc.boardId ? 'page' : undefined}
            {...stylex.props(
              nav.navItem,
              styles.name,
              snapshot.active?.boardId === doc.boardId && nav.activeItem,
              snapshot.active?.boardId === doc.boardId && styles.active,
            )}
            disabled={busy}
            onClick={() => void workspace.open(doc.boardId)}
          >
            <PanelsTopLeft size={14} aria-hidden="true" />
            <span {...stylex.props(styles.name)}>{doc.name}</span>
          </Button>
          {selectionCount > 0 && !snapshot.active ? (
            <Button
              data-testid={`board-add-${doc.boardId}`}
              {...stylex.props(styles.button)}
              aria-label={`Ajouter ${selectionCount} image${selectionCount > 1 ? 's' : ''} à ${doc.name}`}
              title={
                canAdd
                  ? 'Ajouter la sélection'
                  : 'Sélectionnez jusqu’à 50 000 images dans une source disponible'
              }
              disabled={busy || !canAdd}
              onClick={() => onAdd(doc.boardId)}
            >
              <Plus size={14} aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      ))}
    </div>
  );
}
interface NameEditorProps {
  readonly editing: 'new' | 'rename';
  readonly initialName: string;
  readonly workspace: BoardDocumentWorkspace;
  readonly busy: boolean;
  readonly saving: boolean;
  readonly onDone: () => void;
}
function BoardNameEditor({ editing, initialName, workspace, busy, saving, onDone }: NameEditorProps) {
  const [name, setName] = useState(initialName);
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    inputRef.current?.focus();
  }, []);
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || busy) return;
    const done = await workspace.command(
      editing === 'new' ? { CreateDocument: { name: name.trim() } } : { Rename: { name: name.trim() } },
    );
    if (done) onDone();
  }
  return (
    <form {...stylex.props(styles.form)} onSubmit={(event) => void submit(event)}>
      <label htmlFor="board-name">{editing === 'new' ? 'Nouveau moodboard' : 'Nom du moodboard'}</label>
      <Input
        ref={inputRef}
        id="board-name"
        data-testid="board-name"
        {...stylex.props(styles.input)}
        value={name}
        maxLength={200}
        required
        onValueChange={setName}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.stopPropagation();
            onDone();
          }
        }}
      />
      <div {...stylex.props(styles.actions)}>
        <Button
          type="submit"
          data-testid="board-save-name"
          {...stylex.props(styles.button)}
          disabled={busy || !name.trim()}
        >
          {editing === 'new' ? 'Créer' : 'Enregistrer'}
        </Button>
        <Button {...stylex.props(styles.button)} disabled={saving} onClick={onDone}>
          Annuler
        </Button>
      </div>
    </form>
  );
}
export function BoardToolbar({
  workspace,
  snapshot,
  session,
}: Pick<Props, 'workspace' | 'snapshot'> & { readonly session?: ReactNode }) {
  const doc = snapshot.active;
  const returnFocus = useRef<HTMLButtonElement>(null);
  const noteTextNotice = useNoteTextNotice(doc?.boardId, doc?.revision);
  const [fitError, setFitError] = useState(false);
  const fit = (selected = false) => {
    if (!doc || snapshot.busy || snapshot.retryable || doc.nodeCount === 0) return;
    setFitError(false);
    void fitViewportBoard({
      boardContext: { boardId: doc.boardId, revision: doc.revision },
      target: { type: selected ? 'selected' : 'all' },
    }).catch(() => setFitError(true));
  };
  const handleKey = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.defaultPrevented ||
      event.isComposing ||
      eventBlocksEditableShortcut(event) ||
      document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"][data-open]')
    )
      return;
    const action = boardShortcut(event);
    if (!action) return;
    event.preventDefault();
    if (snapshot.busy || snapshot.retryable) return;
    if (action === 'close') void workspace.close();
    else if (action === 'fit' || action === 'fitSelected') fit(action === 'fitSelected');
    else if (action === 'selectAll' || action === 'clearSelection')
      void workspace.select({ type: action === 'selectAll' ? 'all' : 'clear' });
    else if (action === 'growSelection' || action === 'shrinkSelection')
      void workspace.resizeSelection(action === 'growSelection' ? 'grow' : 'shrink');
    else if (doc && (action === 'undo' ? doc.undoCount : doc.redoCount) > 0)
      void workspace.command(action === 'undo' ? 'Undo' : 'Redo');
  });
  useEffect(() => {
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, []);
  if (!doc) return null;
  const busy = snapshot.busy || snapshot.retryable;
  return (
    <div
      role="toolbar"
      aria-label="Outils du moodboard"
      data-testid="board-toolbar"
      data-board-revision={doc.revision}
      {...stylex.props(styles.toolbar)}
    >
      <Button
        data-testid="board-close"
        ref={returnFocus}
        {...stylex.props(styles.button)}
        disabled={busy}
        onClick={() => void workspace.close()}
        aria-label="Revenir à la bibliothèque"
      >
        <ArrowLeft size={16} aria-hidden="true" />
      </Button>
      <span data-testid="board-title" {...stylex.props(styles.title)}>
        {doc.name}
      </span>
      <span data-testid="board-node-count" {...stylex.props(styles.count)}>
        {doc.nodeCount} éléments
        {snapshot.selection?.selectedCount
          ? ` · ${snapshot.selection.selectedCount} ${snapshot.selection.selectedCount === 1 ? 'sélectionné' : 'sélectionnés'}`
          : ''}
      </span>
      {session}
      {noteTextNotice !== 'clear' ? (
        <output data-testid="board-note-text-notice" {...stylex.props(styles.count)}>
          {noteTextNotice === 'reduced'
            ? 'Texte moins détaillé · zoomez pour l’affiner'
            : 'Certains textes sont indisponibles'}
        </output>
      ) : null}
      <Button
        data-testid="board-undo"
        {...stylex.props(styles.button)}
        aria-label="Annuler dans le moodboard"
        disabled={busy || doc.undoCount === 0}
        onClick={() => void workspace.command('Undo')}
      >
        <Undo2 size={16} aria-hidden="true" />
      </Button>
      <BoardNotes key={doc.boardId} workspace={workspace} snapshot={snapshot} returnFocus={returnFocus} />
      <Button
        data-testid="board-redo"
        {...stylex.props(styles.button)}
        aria-label="Rétablir dans le moodboard"
        disabled={busy || doc.redoCount === 0}
        onClick={() => void workspace.command('Redo')}
      >
        <Redo2 size={16} aria-hidden="true" />
      </Button>
      <fieldset aria-label="Taille de la sélection" {...stylex.props(styles.sizeControls)}>
        <Button
          data-testid="board-size-shrink"
          {...stylex.props(styles.button)}
          aria-label="Réduire la sélection de 10 %"
          aria-keyshortcuts="Alt+Shift+ArrowDown"
          title="Réduire la sélection de 10 % — Alt + Maj + ↓"
          disabled={busy || !snapshot.selection?.selectedCount}
          onClick={() => void workspace.resizeSelection('shrink')}
        >
          <Minus size={16} aria-hidden="true" />
        </Button>
        <Button
          data-testid="board-size-grow"
          {...stylex.props(styles.button)}
          aria-label="Agrandir la sélection de 10 %"
          aria-keyshortcuts="Alt+Shift+ArrowUp"
          title="Agrandir la sélection de 10 % — Alt + Maj + ↑"
          disabled={busy || !snapshot.selection?.selectedCount}
          onClick={() => void workspace.resizeSelection('grow')}
        >
          <Plus size={16} aria-hidden="true" />
        </Button>
      </fieldset>
      <Button
        data-testid="board-fit"
        {...stylex.props(styles.button)}
        aria-label="Cadrer le moodboard"
        disabled={busy || doc.nodeCount === 0}
        onClick={() => fit()}
      >
        <Scan size={16} aria-hidden="true" />
      </Button>
      <Button
        data-testid="board-fit-selection"
        aria-label="Cadrer la sélection"
        title="Cadrer la sélection"
        {...stylex.props(styles.button)}
        disabled={busy || !snapshot.selection?.selectedCount}
        onClick={() => fit(true)}
      >
        <Focus size={16} aria-hidden="true" />
      </Button>
      {fitError ? (
        <span role="alert" {...stylex.props(styles.error)}>
          Cadrage indisponible
        </span>
      ) : null}
    </div>
  );
}
