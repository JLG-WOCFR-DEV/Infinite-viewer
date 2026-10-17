import { Button } from '@base-ui/react/button';
import { Dialog } from '@base-ui/react/dialog';
import * as stylex from '@stylexjs/stylex';
import { useId, type RefObject } from 'react';
import type { BoardDocumentWorkspace, BoardWorkspaceSnapshot } from '../board-document-workspace';
import { noteEditorReturnFocus, type NoteEditorSession } from './board-note-editor-model';
import { useNoteEditor } from './use-note-editor';
import { noteEditorStyles as styles } from './board-note-editor.stylex';

interface Props {
  readonly session: NoteEditorSession;
  readonly workspace: BoardDocumentWorkspace;
  readonly snapshot: BoardWorkspaceSnapshot;
  readonly trigger: RefObject<HTMLButtonElement | null>;
  readonly returnFocus: RefObject<HTMLButtonElement | null>;
  readonly container: RefObject<HTMLSpanElement | null>;
  readonly onClose: () => void;
}
export function BoardNoteEditor({
  session,
  workspace,
  snapshot,
  trigger,
  returnFocus,
  container,
  onClose,
}: Props) {
  const editor = useNoteEditor({ session, workspace, snapshot, onClose });
  const { base, field, busy, confirmingDiscard, keepDraftButton, requestClose, settleDiscard } = editor;
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open && (!busy || confirmingDiscard)) requestClose();
      }}
    >
      <Dialog.Portal container={container}>
        <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
        <Dialog.Popup
          data-testid="board-note-editor"
          role={confirmingDiscard ? 'alertdialog' : 'dialog'}
          initialFocus={field}
          finalFocus={() => noteEditorReturnFocus(trigger.current, returnFocus.current)}
          {...stylex.props(styles.popup)}
        >
          <Dialog.Title {...stylex.props(styles.title)}>
            {confirmingDiscard
              ? 'Abandonner le brouillon ?'
              : base.mode === 'create'
                ? 'Nouvelle note'
                : 'Modifier la note'}
          </Dialog.Title>
          <Dialog.Description {...stylex.props(styles.description)}>
            {confirmingDiscard
              ? 'Le texte non enregistré sera perdu.'
              : base.mode === 'create'
                ? 'La note sera ajoutée au centre de la vue.'
                : 'Le texte appartient à cette note du moodboard.'}
          </Dialog.Description>
          {confirmingDiscard ? (
            <div {...stylex.props(styles.footer)}>
              <Button
                ref={keepDraftButton}
                data-testid="board-note-keep-draft"
                onClick={() => settleDiscard(false)}
                {...stylex.props(styles.button)}
              >
                Continuer à écrire
              </Button>
              <Button
                data-testid="board-note-discard"
                onClick={() => settleDiscard(true)}
                {...stylex.props(styles.button)}
              >
                Abandonner le brouillon
              </Button>
            </div>
          ) : (
            <NoteEditorForm editor={editor} />
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function NoteEditorForm({ editor }: { readonly editor: ReturnType<typeof useNoteEditor> }) {
  const {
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
    requestClose,
  } = editor;
  const fieldId = useId();
  const errorId = useId();
  return (
    <form onSubmit={(event) => void save(event)} {...stylex.props(styles.form)} aria-busy={busy}>
      <label htmlFor={fieldId} {...stylex.props(styles.label)}>
        Texte de la note
      </label>
      <textarea
        ref={field}
        id={fieldId}
        data-testid="board-note-draft"
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        disabled={busy || uncertain}
        aria-invalid={!valid}
        aria-describedby={errorId}
        {...stylex.props(styles.field)}
      />
      <p id={errorId} {...stylex.props(valid ? styles.hint : styles.error)}>
        {valid
          ? '8 Kio maximum. Les retours à la ligne sont conservés.'
          : 'Réduisez le texte à 8 Kio et retirez les caractères de contrôle non pris en charge.'}
      </p>
      {error ? (
        <p role="alert" data-testid="board-note-error" {...stylex.props(styles.error)}>
          {error}
        </p>
      ) : null}
      {uncertain ? (
        <Button
          data-testid="board-note-retry"
          onClick={() => void retry()}
          disabled={busy}
          {...stylex.props(styles.button)}
        >
          Confirmer l’enregistrement
        </Button>
      ) : error ? (
        <Button
          data-testid="board-note-reload"
          onClick={() => void reload()}
          disabled={busy}
          {...stylex.props(styles.button)}
        >
          {base.mode === 'create'
            ? 'Actualiser le placement en conservant le texte'
            : 'Abandonner le brouillon et recharger la note'}
        </Button>
      ) : null}
      <div {...stylex.props(styles.footer)}>
        <Button
          data-testid="board-note-cancel"
          onClick={requestClose}
          disabled={busy}
          {...stylex.props(styles.button)}
        >
          {uncertain ? 'Fermer' : 'Annuler'}
        </Button>
        <Button
          type="submit"
          data-testid="board-note-save"
          disabled={busy || uncertain || !valid || !changed}
          {...stylex.props(styles.button)}
        >
          {base.mode === 'create' ? 'Ajouter la note' : 'Enregistrer'}
        </Button>
      </div>
    </form>
  );
}
