import type { ViewportColorReadout } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { X } from 'lucide-react';

interface PhotoColorReadoutProps {
  readonly active: boolean;
  readonly sample: ViewportColorReadout | null;
  readonly status: string | null;
  readonly pixelGrid: boolean;
  readonly previewLimited: boolean;
  readonly onClose: () => void;
}

const styles = stylex.create({
  root: {
    position: 'absolute',
    top: 12,
    right: 12,
    maxWidth: 'min(310px, calc(100% - 24px))',
    display: 'grid',
    gap: 5,
    padding: '8px 10px',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeCaption,
    userSelect: 'text',
  },
  header: { display: 'flex', alignItems: 'center', gap: 12, justifyContent: 'space-between' },
  values: { fontFamily: viewerTokens.fontMono, margin: 0, lineHeight: 1.6 },
  hint: { color: viewerTokens.textMuted, margin: 0, lineHeight: 1.45 },
});

export function PhotoColorReadout({
  active,
  sample,
  status,
  pixelGrid,
  previewLimited,
  onClose,
}: PhotoColorReadoutProps) {
  if (!active && !pixelGrid) return null;
  return (
    <aside
      data-testid="photo-pixel-inspection"
      aria-label="Inspection des pixels"
      {...stylex.props(styles.root)}
    >
      {active ? (
        <>
          <div {...stylex.props(styles.header)}>
            <strong>Pipette · sRGB</strong>
            <IconButton
              data-testid="photo-color-close"
              label="Quitter la pipette (Échap)"
              icon={<X size={14} />}
              onClick={onClose}
            />
          </div>
          {sample ? (
            <>
              <p data-testid="photo-color-value" {...stylex.props(styles.values)}>
                {sample.hex}
                <br />
                {sample.rgb} · α {sample.opacityPercent} %
              </p>
              <p data-testid="photo-color-precision" {...stylex.props(styles.hint)}>
                {sample.sourceComplete ? 'Pixels source' : 'Aperçu réduit'} · {sample.sampleWidth} ×{' '}
                {sample.sampleHeight}
                <br />
                Position {sample.x}, {sample.y}
              </p>
            </>
          ) : null}
          <output {...stylex.props(styles.hint)}>
            {status ??
              'Cliquez sur l’image pour lire une couleur. Les valeurs peuvent être sélectionnées et copiées.'}
          </output>
        </>
      ) : null}
      {pixelGrid ? (
        <p data-testid="photo-pixel-grid-hint" {...stylex.props(styles.hint)}>
          Grille {previewLimited ? 'de l’aperçu réduit' : 'des pixels affichés'} · visible au zoom ≥ 8×.
        </p>
      ) : null}
    </aside>
  );
}
