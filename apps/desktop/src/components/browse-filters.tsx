import { Collapsible } from '@base-ui/react/collapsible';
import {
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  type BrowseClassificationFilter,
  type BrowseSort,
} from '@infinite-viewer/contracts';
import { chromeMetrics, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { ChevronRight, Heart } from 'lucide-react';
import { useState, type Dispatch, type SetStateAction } from 'react';

import { BROWSE_SORT_FIELD_LABELS, BROWSE_SORT_FIELDS, nextBrowseSort } from '../browse-sort-model';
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
  readonly sort: BrowseSort;
  readonly setSort: (sort: BrowseSort) => void;
}

const styles = stylex.create({
  section: {
    paddingInline: chromeMetrics.sectionPadding,
    flexShrink: 0,
  },
  header: {
    width: '100%',
    minHeight: chromeMetrics.controlSize,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 600,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surface, color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
  },
  label: { flex: 1 },
  expandedChevron: { transform: 'rotate(90deg)' },
  panel: { paddingTop: 8 },
  result: {
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontSans,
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
    fontFamily: viewerTokens.fontSans,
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
  sort,
  setSort,
}: BrowseFiltersProps) {
  const active = filter.minimumRating !== null || filter.favoriteOnly || filter.label !== null;
  const [open, setOpen] = useState(active);

  return (
    <Collapsible.Root
      open={open}
      onOpenChange={setOpen}
      render={<section />}
      {...stylex.props(styles.section)}
      aria-labelledby="browse-filter-heading"
    >
      <Collapsible.Trigger
        data-testid="browse-filters-toggle"
        id="browse-filter-heading"
        {...stylex.props(styles.header)}
      >
        <ChevronRight size={12} aria-hidden="true" {...stylex.props(open && styles.expandedChevron)} />
        <span {...stylex.props(styles.label)}>Filtres</span>
        <span data-testid="filter-result" aria-live="polite" {...stylex.props(styles.result)}>
          {loading ? '…' : open || active ? `${total}/${catalogTotal}` : ''}
        </span>
      </Collapsible.Trigger>
      <Collapsible.Panel keepMounted {...stylex.props(styles.panel)}>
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
          <div {...stylex.props(styles.row)} aria-label="Tri">
            {BROWSE_SORT_FIELDS.map((field) => {
              const isPressed = sort.field === field;
              return (
                <button
                  key={field}
                  type="button"
                  data-testid={`browse-sort-${field}`}
                  aria-label={`${BROWSE_SORT_FIELD_LABELS[field]}${isPressed ? `, ${sort.direction === 'asc' ? 'croissant' : 'décroissant'}` : ''}`}
                  aria-pressed={isPressed}
                  {...stylex.props(styles.button, isPressed && styles.activeButton)}
                  disabled={disabled}
                  onClick={() => setSort(nextBrowseSort(sort, field))}
                >
                  {BROWSE_SORT_FIELD_LABELS[field]}
                  {isPressed ? (sort.direction === 'asc' ? ' ↑' : ' ↓') : ''}
                </button>
              );
            })}
          </div>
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
        </div>
      </Collapsible.Panel>
      {error ? (
        <p role="alert" {...stylex.props(styles.error)}>
          {error}
        </p>
      ) : null}
    </Collapsible.Root>
  );
}
