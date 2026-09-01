import {
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  type BrowseClassificationFilter,
} from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Heart } from 'lucide-react';
import type { Dispatch, SetStateAction } from 'react';

import { ASSET_LABELS } from '../classification-options';

interface BrowseFiltersProps {
  readonly favoritesVisible: boolean;
  readonly filter: BrowseClassificationFilter;
  readonly total: number;
  readonly catalogTotal: number;
  readonly loading: boolean;
  readonly error: string | null;
  readonly disabled: boolean;
  readonly setFilter: Dispatch<SetStateAction<BrowseClassificationFilter>>;
}

const styles = stylex.create({
  section: {
    padding: '13px 12px 8px',
  },
  header: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 8,
    marginBottom: 8,
  },
  label: {
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  result: {
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
  },
  group: {
    display: 'grid',
    gap: 7,
  },
  row: {
    display: 'flex',
    alignItems: 'center',
    gap: 4,
  },
  button: {
    minWidth: 30,
    height: 28,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 5,
    padding: '0 7px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  wideButton: {
    flex: 1,
  },
  activeButton: {
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
  },
  clear: {
    minHeight: 24,
    marginTop: 1,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
      textDecoration: 'underline',
      textUnderlineOffset: 3,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
  },
  error: {
    margin: 0,
    color: viewerTokens.danger,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.35,
  },
});

export function BrowseFilters({
  favoritesVisible,
  filter,
  total,
  catalogTotal,
  loading,
  error,
  disabled,
  setFilter,
}: BrowseFiltersProps) {
  const active = filter.minimumRating !== null || filter.favoriteOnly || filter.label !== null;

  return (
    <section {...stylex.props(styles.section)} aria-labelledby="browse-filter-heading">
      <div {...stylex.props(styles.header)}>
        <p id="browse-filter-heading" {...stylex.props(styles.label)}>
          Filtres
        </p>
        <span data-testid="filter-result" aria-live="polite" {...stylex.props(styles.result)}>
          {loading ? '…' : `${total}/${catalogTotal}`}
        </span>
      </div>
      <div {...stylex.props(styles.group)}>
        <div {...stylex.props(styles.row)} aria-label="Note minimale">
          {[1, 2, 3, 4, 5].map((rating) => {
            const isPressed = filter.minimumRating === rating;
            return (
              <button
                key={rating}
                type="button"
                data-testid={`filter-rating-${rating}`}
                aria-label={`Note minimale ${rating} sur 5`}
                aria-pressed={isPressed}
                {...stylex.props(styles.button, isPressed && styles.activeButton)}
                disabled={disabled}
                onClick={() =>
                  setFilter((current) => ({
                    ...current,
                    minimumRating: current.minimumRating === rating ? null : rating,
                  }))
                }
              >
                {rating}+
              </button>
            );
          })}
        </div>
        {favoritesVisible ? (
          <button
            type="button"
            data-testid="filter-favorite"
            aria-pressed={filter.favoriteOnly}
            {...stylex.props(styles.button, styles.wideButton, filter.favoriteOnly && styles.activeButton)}
            disabled={disabled}
            onClick={() => setFilter((current) => ({ ...current, favoriteOnly: !current.favoriteOnly }))}
          >
            <Heart size={13} aria-hidden="true" /> Favoris uniquement
          </button>
        ) : null}
        <div {...stylex.props(styles.row)} aria-label="Libellé">
          {ASSET_LABELS.map((entry) => {
            const isPressed = filter.label === entry.value;
            return (
              <button
                key={entry.value}
                type="button"
                data-testid={`filter-label-${entry.value}`}
                aria-label={`Libellé ${entry.label}`}
                aria-pressed={isPressed}
                {...stylex.props(styles.button, styles.wideButton, isPressed && styles.activeButton)}
                disabled={disabled}
                onClick={() =>
                  setFilter((current) => ({
                    ...current,
                    label: current.label === entry.value ? null : entry.value,
                  }))
                }
              >
                {entry.label.slice(0, 1)}
              </button>
            );
          })}
        </div>
        {active ? (
          <button
            type="button"
            data-testid="filter-clear"
            {...stylex.props(styles.clear)}
            disabled={disabled}
            onClick={() => setFilter(EMPTY_BROWSE_CLASSIFICATION_FILTER)}
          >
            Effacer les filtres
          </button>
        ) : null}
        {error ? (
          <p role="alert" {...stylex.props(styles.error)}>
            {error}
          </p>
        ) : null}
      </div>
    </section>
  );
}
