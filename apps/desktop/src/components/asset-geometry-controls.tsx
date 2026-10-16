import type { BrowseAsset, RotationDirection } from '@infinite-viewer/contracts';
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { RotateCcw, RotateCw } from 'lucide-react';

import { CROP_PRESETS, isCropPresetActive, type CropDraft } from '../geometry-model';
import { assetGeometryControlsPresentation } from './asset-geometry-controls-model';

interface AssetGeometryControlsProps {
  readonly asset: BrowseAsset;
  readonly displayAsset: BrowseAsset;
  readonly selectionCount: number;
  readonly saving: boolean;
  readonly error: string | null;
  readonly draft: CropDraft | null;
  readonly editingControlsVisible: boolean;
  readonly rotationControlsVisible: boolean;
  readonly onRotate: (direction: RotationDirection) => Promise<void> | void;
  readonly onStraightenChange: (straightenDegrees: number) => void;
  readonly onSetFreeCrop: () => void;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onCancelCrop: () => void;
  readonly onApplyCrop: () => Promise<void> | void;
}

const styles = stylex.create({
  root: {
    margin: '14px 12px 0',
    paddingTop: 12,
  },
  header: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    marginBottom: 8,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 650,
  },
  saving: {
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
  },
  buttonRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
  },
  button: {
    height: 34,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  heading: {
    margin: '12px 0 7px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 650,
  },
  straightenRow: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 52px',
    alignItems: 'center',
    gap: 8,
    marginTop: 8,
  },
  straightenSlider: {
    width: '100%',
    accentColor: viewerTokens.accent,
  },
  straightenValue: {
    minWidth: 0,
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    textAlign: 'right',
  },
  straightenReset: {
    marginTop: 6,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': { color: viewerTokens.text },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
  },
  cropPresetGrid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(3, minmax(0, 1fr))',
    gap: 5,
    minWidth: 0,
    margin: 0,
    padding: 0,
    border: 0,
  },
  cropPresetButton: {
    minWidth: 0,
    height: 30,
    padding: '0 5px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  activeCropPresetButton: {
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
  },
  cropPending: {
    margin: '8px 0 0',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.35,
  },
  cropActionRow: {
    display: 'grid',
    gridTemplateColumns: '1fr 1fr',
    gap: 6,
    marginTop: 8,
  },
  cropApplyButton: {
    color: viewerTokens.text,
    ':hover': {
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
  },
  error: {
    margin: '8px 0 0',
    color: viewerTokens.danger,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.35,
  },
});

export function AssetGeometryControls({
  asset,
  displayAsset,
  selectionCount,
  saving,
  error,
  draft,
  editingControlsVisible,
  rotationControlsVisible,
  onRotate,
  onStraightenChange,
  onSetFreeCrop,
  onSetCrop,
  onCancelCrop,
  onApplyCrop,
}: AssetGeometryControlsProps) {
  const freeCropActive = draft?.assetId === asset.assetId && draft.lockedAspectRatio === null;
  const presentation = assetGeometryControlsPresentation(editingControlsVisible, rotationControlsVisible);

  return (
    <section data-testid="geometry-controls" {...stylex.props(styles.root)} aria-label="Géométrie de l’image">
      <div {...stylex.props(styles.header)}>
        <span>
          {presentation.heading}
          {selectionCount > 1 ? ` · ${selectionCount.toLocaleString('fr-FR')} images` : ''}
        </span>
        {saving ? <span {...stylex.props(styles.saving)}>ENREGISTREMENT…</span> : null}
      </div>
      {rotationControlsVisible ? (
        <div {...stylex.props(styles.buttonRow)}>
          <IconButton
            data-testid="geometry-rotate-left"
            label="Pivoter à gauche"
            icon={<RotateCcw size={16} strokeWidth={1.7} />}
            disabled={saving || draft !== null}
            onClick={() => void onRotate('counterclockwise')}
          />
          <IconButton
            data-testid="geometry-rotate-right"
            label="Pivoter à droite"
            icon={<RotateCw size={16} strokeWidth={1.7} />}
            disabled={saving || draft !== null}
            onClick={() => void onRotate('clockwise')}
          />
        </div>
      ) : null}
      {editingControlsVisible ? (
        <>
          <p {...stylex.props(styles.heading)}>Redressement fin · image active</p>
          <div {...stylex.props(styles.straightenRow)}>
            <input
              type="range"
              data-testid="geometry-straighten"
              min={-45}
              max={45}
              step={0.1}
              value={displayAsset.straightenDegrees}
              {...stylex.props(styles.straightenSlider)}
              aria-label="Angle de redressement"
              disabled={saving}
              onChange={(event) => onStraightenChange(Number(event.currentTarget.value))}
            />
            <output {...stylex.props(styles.straightenValue)}>
              {displayAsset.straightenDegrees.toFixed(1)}°
            </output>
          </div>
          <button
            type="button"
            {...stylex.props(styles.straightenReset)}
            disabled={saving || displayAsset.straightenDegrees === 0}
            onClick={() => onStraightenChange(0)}
          >
            Réinitialiser le redressement
          </button>
          <p {...stylex.props(styles.heading)}>Ratio de recadrage · image active</p>
          <fieldset {...stylex.props(styles.cropPresetGrid)} aria-label="Ratio de recadrage">
            <button
              type="button"
              data-testid="geometry-crop-free"
              {...stylex.props(styles.cropPresetButton, freeCropActive && styles.activeCropPresetButton)}
              aria-pressed={freeCropActive}
              disabled={saving}
              onClick={onSetFreeCrop}
            >
              Libre
            </button>
            {CROP_PRESETS.map((preset) => {
              const active = isCropPresetActive(displayAsset, preset.aspectRatio);
              return (
                <button
                  key={preset.label}
                  data-testid={`geometry-crop-${preset.label}`}
                  type="button"
                  {...stylex.props(styles.cropPresetButton, active && styles.activeCropPresetButton)}
                  aria-pressed={active}
                  disabled={saving || (active && draft === null)}
                  onClick={() => onSetCrop(preset.aspectRatio)}
                >
                  {preset.label}
                </button>
              );
            })}
          </fieldset>
          {draft ? (
            <>
              <p {...stylex.props(styles.cropPending)}>
                Aperçu non destructif · Entrée applique · Échap annule
              </p>
              <div {...stylex.props(styles.cropActionRow)}>
                <button
                  type="button"
                  data-testid="geometry-crop-cancel"
                  {...stylex.props(styles.button)}
                  disabled={saving}
                  onClick={onCancelCrop}
                >
                  Annuler
                </button>
                <button
                  type="button"
                  data-testid="geometry-crop-apply"
                  {...stylex.props(styles.button, styles.cropApplyButton)}
                  disabled={saving}
                  onClick={() => void onApplyCrop()}
                >
                  Appliquer
                </button>
              </div>
            </>
          ) : null}
        </>
      ) : null}
      {error ? <p {...stylex.props(styles.error)}>{error}</p> : null}
    </section>
  );
}
