import { Button } from '@base-ui/react/button';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef } from 'react';
import type { useBoardSession } from '../hooks/use-board-session';

const styles = stylex.create({
  group: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    minWidth: 0,
    minInlineSize: 0,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    flexShrink: 0,
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
  text: {
    display: 'flex',
    flexDirection: 'column',
    minWidth: 0,
    maxWidth: 240,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.3,
    color: viewerTokens.textMuted,
  },
  failure: { color: viewerTokens.danger },
  button: {
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    minHeight: 32,
    padding: '0 8px',
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    font: 'inherit',
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
    ':disabled': { opacity: 0.45, cursor: 'default' },
  },
});
const labels = {
  idle: 'Aucune vue à enregistrer',
  modified: 'Vue modifiée',
  saving: 'Enregistrement de la vue…',
  unconfirmed: 'Enregistrement non confirmé',
  recoveryRequired: 'Vue à récupérer',
  saved: 'Vue enregistrée',
};
export function BoardSessionStatus({ session }: { readonly session: ReturnType<typeof useBoardSession> }) {
  const { snapshot, workspace, available } = session;
  const { status, pending, terminal, error, selectionError } = snapshot;
  const group = useRef<HTMLFieldSetElement>(null);
  const restoreFocus = useRef(false);
  useEffect(() => {
    if (!pending && restoreFocus.current) {
      restoreFocus.current = false;
      if (document.activeElement === document.body) group.current?.focus();
    }
  }, [pending]);
  if (!available) return null;
  const action = !error && !terminal ? status?.action : null;
  const detail = status?.failure
    ? status.failure.kind === 'preparationFailed'
      ? 'Capture échouée.'
      : 'Sauvegarde refusée.'
    : terminal
      ? 'La vérification nécessite une relance.'
      : selectionError
        ? 'Le compteur de sélection est à actualiser.'
        : null;
  return (
    <fieldset
      ref={group}
      tabIndex={-1}
      aria-label="Sauvegarde de la vue"
      data-testid="board-session-status"
      {...stylex.props(styles.group)}
    >
      <output aria-live="polite" aria-atomic="true" {...stylex.props(styles.text)}>
        <span data-testid="board-session-label">
          {error
            ? 'Statut de sauvegarde indisponible'
            : status && snapshot.ready
              ? labels[status.state]
              : 'Vérification de la vue…'}
        </span>
        {detail ? (
          <span
            data-testid="board-session-detail"
            {...stylex.props((status?.failure || terminal) && styles.failure)}
          >
            {detail}
          </span>
        ) : null}
      </output>
      {action || pending ? (
        <Button
          data-testid="board-session-action"
          aria-label={
            pending
              ? 'Enregistrement de la vue en cours'
              : action?.kind === 'recover'
                ? 'Récupérer la vue'
                : 'Reprendre l’enregistrement de la vue'
          }
          disabled={!snapshot.ready || pending || terminal || Boolean(error)}
          {...stylex.props(styles.button)}
          onClick={() => {
            restoreFocus.current = true;
            void workspace.perform();
          }}
        >
          {pending ? 'En cours…' : action?.kind === 'recover' ? 'Récupérer' : 'Reprendre'}
        </Button>
      ) : null}
      {!terminal && !pending && (error || selectionError) ? (
        <Button
          data-testid="board-session-refresh"
          {...stylex.props(styles.button)}
          onClick={() => void workspace.refresh()}
        >
          Actualiser
        </Button>
      ) : null}
    </fieldset>
  );
}
