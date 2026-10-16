import { AlertDialog } from '@base-ui/react/alert-dialog';
import { Dialog } from '@base-ui/react/dialog';
import type { TrashHistoryEntry, ThemeMode } from '@infinite-viewer/contracts';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Trash2, X } from 'lucide-react';
import { useState } from 'react';
import type { useTrashHistory } from '../hooks/use-trash-history';
import type { UiPreferences } from '../stores/use-ui-store';

const labels = {
  prepared: 'Action à vérifier',
  moved: 'Mise à la corbeille à terminer',
  trashed: 'À la corbeille',
  restoring: 'Restauration à terminer',
  restored: 'Restauré',
  cancelled: 'Annulé · fichier conservé',
} as const;
const failures = {
  'source-unavailable':
    'Vérifiez l’accès au fichier et au dossier d’origine, et que le nom du fichier est libre.',
  'receipt-unavailable': 'Vérifiez le fichier, la corbeille et l’accès au catalogue, puis réessayez.',
  'identity-changed':
    'Le dossier ou le fichier a été remplacé. Rétablissez son emplacement avant de réessayer.',
  'catalogue-unavailable':
    'L’historique n’a pas pu être enregistré. Réessayez quand le catalogue est accessible.',
} as const;
const styles = stylex.create({
  backdrop: { position: 'fixed', inset: 0, zIndex: 90, backgroundColor: 'rgb(0 0 0 / 46%)' },
  popup: {
    position: 'fixed',
    top: '50%',
    left: '50%',
    transform: 'translate(-50%, -50%)',
    zIndex: 91,
    width: 'min(640px, calc(100vw - 32px))',
    maxHeight: 'calc(100dvh - 32px)',
    display: 'flex',
    flexDirection: 'column',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusLarge,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    boxShadow: `0 24px 80px ${viewerTokens.shadow}`,
    outline: 'none',
  },
  header: { display: 'flex', alignItems: 'center', gap: 12, padding: '18px 20px 12px' },
  heading: { flex: 1, minWidth: 0 },
  title: { margin: 0, fontSize: viewerTokens.fontSizeTitle, fontWeight: 650 },
  description: {
    margin: '4px 0 0',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.5,
  },
  close: {
    width: 32,
    height: 32,
    display: 'grid',
    placeItems: 'center',
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    borderRadius: viewerTokens.radiusSmall,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
  body: { minHeight: 120, overflowY: 'auto', padding: '0 20px 12px' },
  list: { listStyle: 'none', padding: 0, margin: 0 },
  row: {
    display: 'flex',
    alignItems: 'center',
    gap: 16,
    padding: '12px 0',
    '@media (max-width: 480px)': { flexWrap: 'wrap', gap: 8 },
  },
  details: { flex: 1, minWidth: 0 },
  name: {
    display: 'block',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    fontWeight: 550,
  },
  secondary: {
    margin: '4px 0 0',
    fontSize: viewerTokens.fontSizeLabel,
    color: viewerTokens.textMuted,
    lineHeight: 1.5,
  },
  actions: { display: 'flex', gap: 4, flexShrink: 0 },
  button: {
    minHeight: 32,
    padding: '0 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    font: 'inherit',
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
    ':disabled': { opacity: 0.45, cursor: 'default' },
  },
  primary: { backgroundColor: viewerTokens.surfaceRaised },
  footer: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '12px 20px',
    borderTop: `1px solid ${viewerTokens.border}`,
    flexWrap: 'wrap',
  },
  count: {
    flex: 1,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    fontVariantNumeric: 'tabular-nums',
  },
  error: { color: viewerTokens.danger, lineHeight: 1.5 },
  confirmation: { zIndex: 93, width: 'min(440px, calc(100vw - 32px))', padding: 20 },
  confirmBackdrop: { zIndex: 92 },
  confirmationActions: { display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 20 },
});

type Controller = ReturnType<typeof useTrashHistory>;
interface Props {
  readonly history: Controller;
  readonly theme: ThemeMode;
  readonly themeStyle: UiPreferences['themeStyle'];
  readonly filePending: boolean;
}
export function TrashHistoryPanel({ history, theme, themeStyle, filePending }: Props) {
  const [forget, setForget] = useState<TrashHistoryEntry | null>(null);
  const themes = [
    themeStyle === 'macos' && theme === 'light' && viewerLightTheme,
    themeStyle === 'shadcn' && theme === 'dark' && viewerShadcnDarkTheme,
    themeStyle === 'shadcn' && theme === 'light' && viewerShadcnLightTheme,
  ];
  const disabled = history.pending || history.loading || filePending;
  const page = history.page;
  return (
    <Dialog.Root open={history.open} onOpenChange={history.changeOpen}>
      <Dialog.Portal>
        <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
        <Dialog.Popup
          data-testid="trash-history-panel"
          {...stylex.props(styles.popup, ...themes)}
          finalFocus={() =>
            document.querySelector<HTMLElement>('[data-testid="viewer-options-trigger"]') ?? true
          }
        >
          <header {...stylex.props(styles.header)}>
            <Trash2 size={20} aria-hidden="true" />
            <div {...stylex.props(styles.heading)}>
              <Dialog.Title {...stylex.props(styles.title)}>Historique de corbeille</Dialog.Title>
              <Dialog.Description {...stylex.props(styles.description)}>
                Retrouvez les fichiers mis à la corbeille depuis Infinite Viewer.
              </Dialog.Description>
            </div>
            <Dialog.Close
              data-testid="trash-history-close"
              aria-label="Fermer l’historique"
              {...stylex.props(styles.close)}
            >
              <X size={16} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div {...stylex.props(styles.body)} aria-busy={history.loading || history.pending}>
            {history.error ? (
              <p role="alert" data-testid="trash-history-error" {...stylex.props(styles.error)}>
                {history.error}
              </p>
            ) : null}
            <output data-testid="trash-history-status" {...stylex.props(styles.secondary)}>
              {history.pending
                ? 'Action en cours… Vous pouvez fermer cette fenêtre.'
                : history.loading
                  ? 'Chargement de l’historique…'
                  : history.message}
            </output>
            {page && !page.supported ? (
              <p>La récupération persistante est disponible dans l’application macOS.</p>
            ) : page?.entries.length === 0 ? (
              <p {...stylex.props(styles.secondary)}>
                Aucun fichier dans l’historique. Les prochaines mises à la corbeille apparaîtront ici.
              </p>
            ) : null}
            {page && page.active >= page.capacity ? (
              <p {...stylex.props(styles.secondary)}>
                L’historique est plein. Retirez des entrées terminées pour permettre de nouvelles mises à la
                corbeille.
              </p>
            ) : null}
            <ul {...stylex.props(styles.list)}>
              {page?.entries.map((entry) => {
                const unfinished =
                  entry.state === 'prepared' || entry.state === 'moved' || entry.state === 'restoring';
                return (
                  <li
                    key={entry.operationId}
                    data-testid={`trash-history-row-${entry.operationId}`}
                    {...stylex.props(styles.row)}
                  >
                    <div {...stylex.props(styles.details)}>
                      <span title={entry.fileName} {...stylex.props(styles.name)}>
                        {entry.fileName}
                      </span>
                      <p {...stylex.props(styles.secondary)}>
                        {labels[entry.state]} ·{' '}
                        {new Date(entry.updatedAtMs).toLocaleDateString('fr', {
                          day: 'numeric',
                          month: 'short',
                          year: 'numeric',
                        })}
                      </p>
                      {entry.failureCode ? (
                        <p {...stylex.props(styles.secondary)}>{failures[entry.failureCode]}</p>
                      ) : null}
                    </div>
                    <div {...stylex.props(styles.actions)}>
                      {unfinished || entry.state === 'trashed' ? (
                        <button
                          type="button"
                          data-testid="trash-history-apply"
                          disabled={disabled}
                          aria-label={`${unfinished ? 'Réexaminer' : 'Restaurer'} ${entry.fileName}`}
                          {...stylex.props(styles.button, styles.primary)}
                          onClick={() =>
                            void history.act(entry.operationId, unfinished ? 'recover' : 'restore')
                          }
                        >
                          {unfinished ? 'Réexaminer' : 'Restaurer'}
                        </button>
                      ) : null}
                      {!unfinished ? (
                        <button
                          type="button"
                          data-testid="trash-history-forget"
                          disabled={disabled}
                          aria-label={`Retirer ${entry.fileName} de l’historique`}
                          {...stylex.props(styles.button)}
                          onClick={() => setForget(entry)}
                        >
                          Retirer
                        </button>
                      ) : null}
                    </div>
                  </li>
                );
              })}
            </ul>
          </div>
          <footer {...stylex.props(styles.footer)}>
            <span {...stylex.props(styles.count)}>
              {page?.supported
                ? `${page.total} entrée${page.total === 1 ? '' : 's'} · page ${history.pageNumber}`
                : ''}
            </span>
            <button
              type="button"
              data-testid="trash-history-refresh"
              disabled={disabled}
              onClick={history.refresh}
              {...stylex.props(styles.button)}
            >
              Actualiser
            </button>
            <button
              type="button"
              data-testid="trash-history-previous"
              disabled={disabled || history.pageNumber === 1}
              onClick={() => history.navigate(-1)}
              {...stylex.props(styles.button)}
            >
              Précédent
            </button>
            <button
              type="button"
              data-testid="trash-history-next"
              disabled={disabled || !page?.nextCursor}
              onClick={() => history.navigate(1)}
              {...stylex.props(styles.button)}
            >
              Suivant
            </button>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
      <AlertDialog.Root
        open={forget !== null}
        onOpenChange={(next) => {
          if (!next) setForget(null);
        }}
      >
        <AlertDialog.Portal>
          <AlertDialog.Backdrop {...stylex.props(styles.backdrop, styles.confirmBackdrop)} />
          <AlertDialog.Popup
            data-testid="trash-history-confirm"
            {...stylex.props(styles.popup, styles.confirmation, ...themes)}
          >
            <AlertDialog.Title {...stylex.props(styles.title)}>Retirer cette entrée ?</AlertDialog.Title>
            <AlertDialog.Description {...stylex.props(styles.description)}>
              {forget?.state === 'trashed'
                ? `${forget.fileName} reste à la corbeille. Vous ne pourrez plus le restaurer depuis Infinite Viewer.`
                : 'Seule cette entrée est retirée de l’historique. Le fichier reste à son emplacement.'}
            </AlertDialog.Description>
            <div {...stylex.props(styles.confirmationActions)}>
              <AlertDialog.Close data-testid="trash-history-cancel-forget" {...stylex.props(styles.button)}>
                Conserver
              </AlertDialog.Close>
              <button
                type="button"
                data-testid="trash-history-confirm-forget"
                disabled={disabled}
                {...stylex.props(styles.button, styles.primary)}
                onClick={() => {
                  if (forget) void history.act(forget.operationId, 'forget');
                  setForget(null);
                }}
              >
                Retirer de l’historique
              </button>
            </div>
          </AlertDialog.Popup>
        </AlertDialog.Portal>
      </AlertDialog.Root>
    </Dialog.Root>
  );
}
