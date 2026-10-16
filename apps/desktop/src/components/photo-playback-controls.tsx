import { Button } from '@base-ui/react/button';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef, useState } from 'react';
import type { BrowseAsset } from '@infinite-viewer/contracts';
import {
  controlPhotoPlayback,
  startPhotoPlayback,
  type PhotoPlayback,
  type PlaybackAction,
} from '../services/photo-playback-service';

const styles = stylex.create({
  root: {
    position: 'absolute',
    zIndex: 25,
    left: '50%',
    bottom: 72,
    transform: 'translateX(-50%)',
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    maxWidth: 'calc(100% - 24px)',
    padding: '6px 8px',
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeCaption,
    pointerEvents: 'auto',
  },
  button: {
    padding: '5px 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    cursor: 'pointer',
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}` },
  },
  slider: { width: 'min(160px, 20vw)', accentColor: viewerTokens.accent },
  counter: { fontFamily: viewerTokens.fontMono, whiteSpace: 'nowrap' },
  hidden: { display: 'none' },
  error: {
    position: 'absolute',
    bottom: 72,
    left: 12,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
  },
});

export function PhotoPlaybackControls({
  asset,
  ready,
  pausedForInspection,
  visible,
}: {
  readonly asset: BrowseAsset;
  readonly ready: boolean;
  readonly pausedForInspection: boolean;
  readonly visible: boolean;
}) {
  const [playback, setPlayback] = useState<PhotoPlayback>(null);
  const [error, setError] = useState<string | null>(null);
  const current = useRef(playback);
  useEffect(() => {
    current.current = playback;
  }, [playback]);
  useEffect(() => {
    if (!ready || !/\.(gif|png|apng|webp)$/iu.test(asset.fileName)) return undefined;
    let disposed = false;
    let polling = false;
    void startPhotoPlayback({ assetId: asset.assetId, locationKey: asset.locationKey })
      .then((value) => {
        if (!disposed) setPlayback(value);
      })
      .catch(() => {
        if (!disposed) setError('Animation indisponible pour cette image');
      });
    const timer = window.setInterval(() => {
      if (disposed || polling || !current.current) return;
      polling = true;
      void controlPhotoPlayback('snapshot')
        .then((value) => {
          if (!disposed) setPlayback(value);
        })
        .catch(() => {
          if (!disposed) setError('Lecture interrompue');
        })
        .finally(() => {
          polling = false;
        });
    }, 350);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      void controlPhotoPlayback('stop').catch(() => undefined);
    };
  }, [asset.assetId, asset.locationKey, asset.fileName, ready]);
  useEffect(() => {
    if (pausedForInspection && current.current?.playing)
      void controlPhotoPlayback('pause')
        .then(setPlayback)
        .catch(() => setError('Lecture interrompue'));
  }, [pausedForInspection]);
  const act = (action: PlaybackAction, value?: number) => {
    void controlPhotoPlayback(action, value)
      .then(setPlayback)
      .catch(() => setError('La commande de lecture a échoué'));
  };
  useEffect(() => {
    const keyboard = (event: KeyboardEvent) => {
      if (
        pausedForInspection ||
        event.defaultPrevented ||
        event.repeat ||
        event.ctrlKey ||
        event.altKey ||
        event.metaKey ||
        event.isComposing ||
        event.code !== 'Space' ||
        !current.current
      )
        return;
      const target = event.target;
      if (!(target instanceof HTMLElement) || target.isContentEditable || !target.closest('[role="listbox"]'))
        return;
      event.preventDefault();
      void controlPhotoPlayback(current.current.playing ? 'pause' : 'play')
        .then(setPlayback)
        .catch(() => setError('La commande de lecture a échoué'));
    };
    window.addEventListener('keydown', keyboard, true);
    return () => window.removeEventListener('keydown', keyboard, true);
  }, [pausedForInspection]);
  if (!playback) return error ? <output {...stylex.props(styles.error)}>{error}</output> : null;
  return (
    <div
      data-testid="photo-playback"
      {...stylex.props(styles.root, !visible && styles.hidden)}
      aria-label="Lecture de l’animation"
    >
      <Button
        data-testid="photo-playback-toggle"
        {...stylex.props(styles.button)}
        onClick={() => act(playback.playing ? 'pause' : 'play')}
        disabled={pausedForInspection}
        title="Lecture / pause · Espace"
      >
        {playback.playing ? 'Pause' : 'Lire'}
      </Button>
      <label aria-label="Frame de l’animation">
        <input
          data-testid="photo-playback-frame"
          {...stylex.props(styles.slider)}
          type="range"
          min={0}
          max={playback.frames - 1}
          value={playback.frame}
          onChange={(event) => act('seek', Number(event.currentTarget.value))}
          aria-label="Frame de l’animation"
        />
      </label>
      <span data-testid="photo-playback-position" {...stylex.props(styles.counter)}>
        {playback.frame + 1} / {playback.frames}
      </span>
      <select
        data-testid="photo-playback-speed"
        {...stylex.props(styles.button)}
        value={playback.speed}
        onChange={(event) => act('speed', Number(event.currentTarget.value))}
        aria-label="Vitesse de lecture"
      >
        {[0.25, 0.5, 1, 2, 4].map((speed) => (
          <option key={speed} value={speed}>
            {speed}×
          </option>
        ))}
      </select>
      {error ? <output>{error}</output> : null}
    </div>
  );
}
