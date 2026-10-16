import { ContextMenu } from '@base-ui/react/context-menu';
import type { BrowseAsset } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useRef, useState, type ReactElement } from 'react';

import { runPhotoFileAction, type PhotoFileAction } from '../services/photo-service';

interface PhotoContextMenuProps {
  readonly asset: BrowseAsset | null;
  readonly children: ReactElement;
}

const ACTIONS: ReadonlyArray<{ readonly id: PhotoFileAction; readonly label: string }> = [
  { id: 'copyImage', label: 'Copier l’image' },
  { id: 'copyName', label: 'Copier le nom' },
  { id: 'copyFile', label: 'Copier le fichier' },
  { id: 'copyPath', label: 'Copier le chemin' },
  { id: 'revealInFileManager', label: 'Afficher dans le dossier' },
  { id: 'openDefault', label: 'Ouvrir dans l’application par défaut' },
  { id: 'openWith', label: 'Ouvrir avec…' },
];

const CONFIRMATION: Readonly<Partial<Record<PhotoFileAction, string>>> = {
  copyImage: 'Image copiée',
  copyName: 'Nom copié',
  copyFile: 'Fichier copié',
  copyPath: 'Chemin copié',
};

const styles = stylex.create({
  root: { display: 'contents' },
  positioner: { zIndex: 80 },
  popup: {
    minWidth: 248,
    maxWidth: 'min(320px, calc(100vw - 24px))',
    padding: 4,
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    boxShadow: `0 8px 24px ${viewerTokens.shadow}`,
    outline: 'none',
  },
  name: {
    padding: '6px 8px',
    maxWidth: 296,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
  },
  item: {
    minHeight: 32,
    padding: '6px 8px',
    borderRadius: viewerTokens.radiusSmall,
    outline: 'none',
    cursor: 'default',
    ':is([data-highlighted])': {
      backgroundColor: viewerTokens.surfaceSelected,
      boxShadow: `inset 0 0 0 2px ${viewerTokens.focus}`,
    },
    ':is([data-disabled])': { color: viewerTokens.textMuted },
  },
  separator: { height: 1, margin: '4px 8px', backgroundColor: viewerTokens.border },
  status: {
    position: 'absolute',
    top: 16,
    left: 16,
    zIndex: 30,
    maxWidth: 420,
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: '8px 12px',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeBody,
  },
  close: {
    border: 0,
    padding: 4,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}` },
  },
});

export function PhotoContextMenu({ asset, children }: PhotoContextMenuProps) {
  const [open, setOpen] = useState(false);
  const [target, setTarget] = useState<BrowseAsset | null>(null);
  const [status, setStatus] = useState<{ readonly locationKey: string; readonly message: string } | null>(
    null,
  );
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const portalRef = useRef<HTMLDivElement>(null);
  const keyboardAnchor = useRef<HTMLDivElement>(null);
  const [keyboardOpen, setKeyboardOpen] = useState(false);

  const run = async (action: PhotoFileAction) => {
    if (!target || pending.current) return;
    const snapshot = target;
    pending.current = true;
    setBusy(true);
    setStatus({
      locationKey: snapshot.locationKey,
      message: action === 'copyImage' ? 'Copie de l’image…' : 'Action en cours…',
    });
    try {
      await runPhotoFileAction(action, { assetId: snapshot.assetId, locationKey: snapshot.locationKey });
      const message = CONFIRMATION[action];
      setStatus(message ? { locationKey: snapshot.locationKey, message } : null);
    } catch {
      setStatus({
        locationKey: snapshot.locationKey,
        message: 'Action impossible. Vérifiez que le fichier est disponible, puis réessayez.',
      });
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };

  if (!asset) return children;

  return (
    <ContextMenu.Root
      open={open}
      onOpenChange={(next) => {
        if (next && !asset) return;
        if (next) setTarget(asset);
        setOpen(next);
        if (!next) setKeyboardOpen(false);
      }}
    >
      <div ref={portalRef} {...stylex.props(styles.root)}>
        <ContextMenu.Trigger
          ref={keyboardAnchor}
          render={children}
          onKeyDown={(event) => {
            if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return;
            if (!asset) return;
            event.preventDefault();
            setTarget(asset);
            setKeyboardOpen(true);
            setOpen(true);
          }}
        />
        <ContextMenu.Portal container={portalRef}>
          <ContextMenu.Positioner
            anchor={keyboardOpen ? keyboardAnchor : undefined}
            align="start"
            collisionPadding={12}
            {...stylex.props(styles.positioner)}
          >
            <ContextMenu.Popup
              data-testid="photo-context-menu"
              aria-label="Actions du fichier"
              {...stylex.props(styles.popup)}
            >
              <div {...stylex.props(styles.name)} title={target?.fileName}>
                {target?.fileName}
              </div>
              {ACTIONS.map((action, index) => (
                <div key={action.id}>
                  {index === 4 ? <ContextMenu.Separator {...stylex.props(styles.separator)} /> : null}
                  <ContextMenu.Item
                    data-testid={`photo-action-${action.id}`}
                    disabled={!target || busy}
                    onClick={() => void run(action.id)}
                    {...stylex.props(styles.item)}
                  >
                    {action.label}
                  </ContextMenu.Item>
                </div>
              ))}
            </ContextMenu.Popup>
          </ContextMenu.Positioner>
        </ContextMenu.Portal>
        {status?.locationKey === asset?.locationKey ? (
          <div {...stylex.props(styles.status)}>
            <output data-testid="photo-file-action-status" aria-live="polite">
              {status?.message}
            </output>
            {!busy ? (
              <button
                type="button"
                aria-label="Fermer la confirmation"
                {...stylex.props(styles.close)}
                onClick={() => setStatus(null)}
              >
                ×
              </button>
            ) : null}
          </div>
        ) : null}
      </div>
    </ContextMenu.Root>
  );
}
