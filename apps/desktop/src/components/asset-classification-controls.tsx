import type { AssetClassification, BrowseAsset } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Heart, Star } from 'lucide-react';

import { ASSET_LABELS } from '../classification-options';

interface AssetClassificationControlsProps {
  readonly asset: BrowseAsset;
  readonly selectionCount: number;
  readonly saving: boolean;
  readonly error: string | null;
  readonly favoritesVisible: boolean;
  readonly onChange: (changes: Partial<Omit<AssetClassification, 'assetId'>>) => Promise<void> | void;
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
  ratingRow: {
    display: 'flex',
    gap: 2,
    minWidth: 0,
    margin: '0 0 8px',
    padding: 0,
    border: 0,
  },
  ratingButton: {
    width: 30,
    height: 30,
    display: 'grid',
    placeItems: 'center',
    padding: 0,
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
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
  activeRatingButton: {
    color: viewerTokens.accentInk,
  },
  favoriteButton: {
    width: '100%',
    height: 32,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    marginBottom: 10,
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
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
  activeFavoriteButton: {
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
  },
  labelRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    minWidth: 0,
    margin: 0,
    padding: 0,
    border: 0,
  },
  labelButton: {
    width: 24,
    height: 24,
    display: 'inline-grid',
    placeItems: 'center',
    padding: 0,
    border: 0,
    borderRadius: 999,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  activeLabelButton: {
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
  },
  error: {
    margin: '8px 0 0',
    color: viewerTokens.danger,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.35,
  },
});

export function AssetClassificationControls({
  asset,
  selectionCount,
  saving,
  error,
  favoritesVisible,
  onChange,
}: AssetClassificationControlsProps) {
  return (
    <section {...stylex.props(styles.root)} aria-label="Classement de l’image">
      <div {...stylex.props(styles.header)}>
        <span>
          Classement
          {selectionCount > 1 ? ` · ${selectionCount.toLocaleString('fr-FR')} images` : ''}
        </span>
        {saving ? <span {...stylex.props(styles.saving)}>ENREGISTREMENT…</span> : null}
      </div>
      <fieldset {...stylex.props(styles.ratingRow)} aria-label="Note">
        {[1, 2, 3, 4, 5].map((rating) => (
          <button
            key={rating}
            type="button"
            data-testid={`inspector-rating-${rating.toString()}`}
            {...stylex.props(styles.ratingButton, rating <= asset.rating && styles.activeRatingButton)}
            aria-label={`${rating.toString()} étoile${rating > 1 ? 's' : ''}`}
            aria-pressed={asset.rating === rating}
            disabled={saving}
            onClick={() => void onChange({ rating: asset.rating === rating ? 0 : rating })}
          >
            <Star size={16} fill={rating <= asset.rating ? 'currentColor' : 'none'} />
          </button>
        ))}
      </fieldset>
      {favoritesVisible ? (
        <button
          type="button"
          data-testid="inspector-favorite"
          {...stylex.props(styles.favoriteButton, asset.favorite && styles.activeFavoriteButton)}
          aria-pressed={asset.favorite}
          disabled={saving}
          onClick={() => void onChange({ favorite: !asset.favorite })}
        >
          <Heart size={14} fill={asset.favorite ? 'currentColor' : 'none'} />
          {asset.favorite ? 'Dans les favoris' : 'Ajouter aux favoris'}
        </button>
      ) : null}
      <fieldset {...stylex.props(styles.labelRow)} aria-label="Étiquette">
        {ASSET_LABELS.map((entry) => {
          const active = asset.label === entry.value;
          return (
            <button
              key={entry.value}
              type="button"
              data-testid={`inspector-label-${entry.value}`}
              {...stylex.props(styles.labelButton, active && styles.activeLabelButton)}
              aria-label={`Étiquette ${entry.label}`}
              aria-pressed={active}
              title={entry.label}
              disabled={saving}
              onClick={() => void onChange({ label: active ? null : entry.value })}
            >
              <span aria-hidden="true">{entry.label.slice(0, 1)}</span>
            </button>
          );
        })}
      </fieldset>
      {error ? <p {...stylex.props(styles.error)}>{error}</p> : null}
    </section>
  );
}
