import { Dialog } from '@base-ui/react/dialog';
import { Button } from '@base-ui/react/button';
import * as stylex from '@stylexjs/stylex';
import { useRef } from 'react';
import type { useApplicationClose } from '../hooks/use-application-close';
import { noteEditorStyles as styles } from './board-note-editor.stylex';
const closeStyles = stylex.create({ container: { display: 'contents' } });

export function ApplicationCloseDialog({
  close,
}: {
  readonly close: ReturnType<typeof useApplicationClose>;
}) {
  const { snapshot, workspace } = close;
  const container = useRef<HTMLSpanElement>(null);
  const pending = ['draining', 'recovering', 'prepared', 'closing'].includes(snapshot.phase);
  return (
    <span ref={container} {...stylex.props(closeStyles.container)}>
      {(pending || snapshot.error) && (
        <Dialog.Root
          open
          onOpenChange={(open) => {
            if (!open && !pending) workspace.dismissError();
          }}
        >
          <Dialog.Portal container={container}>
            <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
            <Dialog.Popup data-testid="application-close-dialog" {...stylex.props(styles.popup)}>
              <Dialog.Title {...stylex.props(styles.title)}>
                {snapshot.phase === 'recovering'
                  ? 'Retour au document'
                  : pending
                    ? 'Fermeture en cours'
                    : 'La fenêtre reste ouverte'}
              </Dialog.Title>
              <Dialog.Description {...stylex.props(styles.description)}>
                {snapshot.phase === 'recovering'
                  ? 'La vue et le traitement des images sont en cours de rétablissement.'
                  : pending
                    ? 'Les opérations en cours se terminent et la vue est enregistrée.'
                    : snapshot.error}
              </Dialog.Description>
              {!pending && (
                <div {...stylex.props(styles.footer)}>
                  <Button
                    data-testid="application-close-continue"
                    onClick={workspace.dismissError}
                    {...stylex.props(styles.button)}
                  >
                    Continuer
                  </Button>
                  <Button
                    data-testid="application-close-retry"
                    onClick={() => void workspace.retry()}
                    {...stylex.props(styles.button)}
                  >
                    Réessayer la fermeture
                  </Button>
                </div>
              )}
            </Dialog.Popup>
          </Dialog.Portal>
        </Dialog.Root>
      )}
    </span>
  );
}
