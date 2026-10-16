import { Button } from '@base-ui/react/button';
import type { BrowseAsset } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef, useState } from 'react';
import {
  exportPhotoCopy,
  NEUTRAL_PHOTO_COLOR,
  previewPhotoColor,
  readPhotoColor,
  savePhotoColor,
  type PhotoColor,
} from '../services/photo-edit-service';

const styles = stylex.create({
  root: { margin: '14px 12px', color: viewerTokens.text, fontSize: viewerTokens.fontSizeCaption },
  heading: {
    margin: '0 0 10px',
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 650,
    color: viewerTokens.textMuted,
  },
  row: { display: 'grid', gridTemplateColumns: '1fr 48px', gap: 8, marginBottom: 10 },
  slider: { gridColumn: '1 / -1', width: '100%', accentColor: viewerTokens.accent },
  value: { textAlign: 'right', fontFamily: viewerTokens.fontMono },
  actions: { display: 'flex', flexWrap: 'wrap', gap: 6 },
  button: {
    padding: '6px 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    cursor: 'pointer',
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}` },
    ':disabled': { opacity: 0.45, cursor: 'default' },
  },
  status: { display: 'block' },
  hint: { color: viewerTokens.textMuted, lineHeight: 1.5, margin: '8px 0' },
});
const CHANNELS = [
  { label: 'Exposition', min: -4000, max: 4000, step: 100, id: 'exposure' },
  { label: 'Contraste', min: 0, max: 2000, step: 50, id: 'contrast' },
  { label: 'Saturation', min: 0, max: 2000, step: 50, id: 'saturation' },
] as const;

export function PhotoEditControls({
  asset,
  cropEditing,
}: {
  readonly asset: BrowseAsset;
  readonly cropEditing: boolean;
}) {
  const [color, setColor] = useState<PhotoColor>(NEUTRAL_PHOTO_COLOR);
  const [saved, setSaved] = useState<PhotoColor>(NEUTRAL_PHOTO_COLOR);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const pending = useRef<PhotoColor | null>(null);
  const flushing = useRef<Promise<void> | null>(null);
  const mounted = useRef(true);
  const payload = { assetId: asset.assetId, locationKey: asset.locationKey };
  const desktop = Boolean(window.__TAURI_INTERNALS__);
  const flush = (): Promise<void> => {
    if (flushing.current) return flushing.current;
    flushing.current = (async () => {
      while (pending.current) {
        const next = pending.current;
        pending.current = null;
        // oxlint-disable-next-line no-await-in-loop -- Serialize native preview writes so the newest slider value wins.
        await previewPhotoColor(payload, next);
      }
    })().finally(() => {
      flushing.current = null;
    });
    return flushing.current;
  };
  useEffect(() => {
    let disposed = false;
    mounted.current = true;
    void readPhotoColor({ assetId: asset.assetId, locationKey: asset.locationKey })
      .then((value) => {
        if (!disposed) {
          setColor(value);
          setSaved(value);
        }
      })
      .catch(() => {
        if (!disposed) setStatus('Les réglages ne peuvent pas être lus');
      });
    return () => {
      disposed = true;
      mounted.current = false;
      pending.current = null;
    };
  }, [asset.assetId, asset.locationKey, mounted, pending]);
  const change = (next: PhotoColor) => {
    setColor(next);
    pending.current = next;
    void flush().catch(() => {
      if (mounted.current) setStatus('L’aperçu n’a pas pu être actualisé');
    });
  };
  const perform = async (action: 'save' | 'cancel' | 'export') => {
    if (busy) return;
    setBusy(true);
    setStatus(null);
    try {
      await flush();
      if (action === 'save') {
        await savePhotoColor(payload, color);
        setSaved(color);
        setStatus('Réglages enregistrés');
      } else if (action === 'cancel') {
        await previewPhotoColor(payload, saved);
        setColor(saved);
      } else {
        const result = await exportPhotoCopy(payload);
        if (result) setStatus(`${result.fileName} · ${result.width} × ${result.height}`);
      }
    } catch (error: unknown) {
      setStatus(error instanceof Error ? error.message : 'L’action a échoué');
    } finally {
      setBusy(false);
    }
  };
  const dirty = color.some((value, index) => value !== saved[index]);
  return (
    <section
      data-testid="photo-edit-controls"
      {...stylex.props(styles.root)}
      aria-label="Réglages de l’image"
    >
      <h3 {...stylex.props(styles.heading)}>Couleur</h3>
      {CHANNELS.map((channel, index) => (
        <div key={channel.id} {...stylex.props(styles.row)}>
          <span>{channel.label}</span>
          <output {...stylex.props(styles.value)}>
            {index === 0
              ? `${((color[index] ?? 0) / 1000).toFixed(1)} EV`
              : `${Math.round((color[index] ?? 1000) / 10)} %`}
          </output>
          <input
            data-testid={`photo-edit-${channel.id}`}
            {...stylex.props(styles.slider)}
            type="range"
            aria-label={channel.label}
            min={channel.min}
            max={channel.max}
            step={channel.step}
            value={color[index]}
            disabled={!desktop || busy}
            onChange={(event) => {
              const next: [number, number, number] = [...color];
              next[index] = Number(event.currentTarget.value);
              change(next);
            }}
          />
        </div>
      ))}
      <div {...stylex.props(styles.actions)}>
        <Button
          data-testid="photo-edit-save"
          {...stylex.props(styles.button)}
          disabled={!desktop || busy || !dirty}
          onClick={() => void perform('save')}
        >
          Enregistrer
        </Button>
        <Button
          {...stylex.props(styles.button)}
          disabled={!desktop || busy || !dirty}
          onClick={() => void perform('cancel')}
        >
          Annuler
        </Button>
        <Button
          data-testid="photo-edit-reset"
          {...stylex.props(styles.button)}
          disabled={!desktop || busy}
          onClick={() => change(NEUTRAL_PHOTO_COLOR)}
        >
          Réinitialiser
        </Button>
      </div>
      <p data-testid="photo-edit-preservation-hint" {...stylex.props(styles.hint)}>
        Les réglages et le recadrage préservent le fichier source.
      </p>
      <Button
        data-testid="photo-export-copy"
        {...stylex.props(styles.button)}
        disabled={!desktop || busy || cropEditing}
        onClick={() => void perform('export')}
      >
        {busy ? 'Traitement…' : 'Exporter une copie PNG…'}
      </Button>
      {cropEditing ? <p {...stylex.props(styles.hint)}>Validez le recadrage avant d’exporter.</p> : null}
      {!desktop ? (
        <p {...stylex.props(styles.hint)}>Réglages et export disponibles dans l’application desktop.</p>
      ) : null}
      {status ? (
        <output data-testid="photo-edit-status" {...stylex.props(styles.hint, styles.status)}>
          {status}
        </output>
      ) : null}
    </section>
  );
}
