import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef } from 'react';

import type { PhotoFilmstripItem } from '../photo-filmstrip-model';

interface PhotoFilmstripProps {
  readonly items: ReadonlyArray<PhotoFilmstripItem>;
  readonly onSelect: (locationKey: string) => void;
}

const styles = stylex.create({
  root: {
    position: 'absolute',
    left: 64,
    right: 64,
    bottom: 12,
    zIndex: 12,
    display: 'flex',
    justifyContent: 'center',
    pointerEvents: 'none',
  },
  scroller: {
    display: 'flex',
    gap: 6,
    maxWidth: '100%',
    overflowX: 'auto',
    pointerEvents: 'auto',
    paddingBlock: 4,
    paddingInline: 4,
    scrollbarWidth: 'none',
  },
  item: {
    flex: '0 0 auto',
    maxWidth: 112,
    minWidth: 56,
    height: 40,
    paddingBlock: 0,
    paddingInline: 8,
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.2,
    textAlign: 'center',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    cursor: 'pointer',
    userSelect: 'none',
    ':hover': {
      color: viewerTokens.text,
      backgroundColor: viewerTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
  },
  selected: {
    borderColor: viewerTokens.accent,
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
    ':hover': {
      backgroundColor: viewerTokens.accentStrong,
      color: viewerTokens.accentText,
    },
  },
});

export function PhotoFilmstrip({ items, onSelect }: PhotoFilmstripProps) {
  const selectedRef = useRef<HTMLButtonElement | null>(null);
  const selectedKey = items.find((item) => item.selected)?.locationKey ?? null;

  useEffect(() => {
    if (!selectedKey) return;
    selectedRef.current?.scrollIntoView({
      block: 'nearest',
      inline: 'center',
      behavior: 'smooth',
    });
  }, [selectedKey]);

  if (items.length === 0) return null;

  return (
    <nav data-testid="photo-filmstrip" aria-label="Filmstrip" {...stylex.props(styles.root)}>
      <div {...stylex.props(styles.scroller)}>
        {items.map((item) => (
          <button
            key={item.locationKey}
            ref={item.selected ? selectedRef : undefined}
            type="button"
            data-testid="photo-filmstrip-item"
            data-layout-index={item.layoutIndex}
            data-selected={item.selected ? 'true' : 'false'}
            aria-current={item.selected ? 'true' : undefined}
            aria-label={item.fileName}
            title={item.fileName}
            tabIndex={-1}
            {...stylex.props(styles.item, item.selected && styles.selected)}
            onMouseDown={(event) => event.preventDefault()}
            onClick={(event) => {
              event.stopPropagation();
              onSelect(item.locationKey);
            }}
          >
            {item.fileName}
          </button>
        ))}
      </div>
    </nav>
  );
}
