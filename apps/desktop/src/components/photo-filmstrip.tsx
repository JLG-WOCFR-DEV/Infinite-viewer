import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, useRef, useState } from 'react';

import {
  centeredFilmstripScroll,
  filmstripKeyAction,
  filmstripScrollBehavior,
  PHOTO_NEIGHBOUR_LABEL,
  resolveFilmstripCursor,
  type PhotoFilmstripItem,
} from '../photo-filmstrip-model';

interface PhotoFilmstripProps {
  readonly items: ReadonlyArray<PhotoFilmstripItem>;
  readonly onSelect: (itemId: string) => void;
  /** Moves focus back to the photo viewport. Escape uses this instead of leaving Photo. */
  readonly onReturnToViewport: () => void;
}

const styles = stylex.create({
  root: {
    display: 'flex',
    justifyContent: 'center',
    minWidth: 0,
  },
  scroller: {
    display: 'flex',
    gap: 8,
    maxWidth: '100%',
    overflowX: 'auto',
    pointerEvents: 'auto',
    paddingBlock: 4,
    paddingInline: 4,
    scrollbarWidth: 'none',
  },
  item: {
    flex: '0 0 auto',
    boxSizing: 'border-box',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: 96,
    height: 48,
    paddingBlock: 0,
    paddingInline: 6,
    borderWidth: 2,
    borderStyle: 'solid',
    borderColor: 'transparent',
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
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
      borderColor: viewerTokens.border,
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
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    ':hover': {
      borderColor: viewerTokens.accent,
      backgroundColor: viewerTokens.surfaceRaised,
      color: viewerTokens.text,
    },
  },
  thumbCell: {
    paddingInline: 0,
  },
  thumb: {
    display: 'block',
    width: '100%',
    height: '100%',
    objectFit: 'contain',
    pointerEvents: 'none',
  },
});

function usePrefersReducedMotion(): boolean {
  const [reduced, setReduced] = useState(
    () => typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches,
  );
  useEffect(() => {
    const query = window.matchMedia('(prefers-reduced-motion: reduce)');
    const onChange = () => setReduced(query.matches);
    query.addEventListener('change', onChange);
    return () => query.removeEventListener('change', onChange);
  }, []);
  return reduced;
}

export function PhotoFilmstrip({ items, onSelect, onReturnToViewport }: PhotoFilmstripProps) {
  const scrollerRef = useRef<HTMLDivElement | null>(null);
  const buttonRefs = useRef(new Map<string, HTMLButtonElement>());
  const scrollBehaviorRef = useRef<ScrollBehavior>('smooth');
  const [cursorKey, setCursorKey] = useState<string | null>(null);
  const [stripFocused, setStripFocused] = useState(false);
  const [failedThumbs, setFailedThumbs] = useState<ReadonlySet<string>>(new Set());
  const reducedMotion = usePrefersReducedMotion();
  const selectedKey = items.find((item) => item.selected)?.itemId ?? null;
  const cursor = resolveFilmstripCursor(items, cursorKey, selectedKey, stripFocused);

  useEffect(() => {
    const scroller = scrollerRef.current;
    const item = cursor ? buttonRefs.current.get(cursor) : undefined;
    if (!scroller || !item) return;
    const left = centeredFilmstripScroll(scroller, item);
    scroller.scrollTo({ left, behavior: scrollBehaviorRef.current });
    scrollBehaviorRef.current = reducedMotion ? 'auto' : 'smooth';
  }, [cursor, reducedMotion]);

  if (items.length === 0) return null;

  return (
    <div {...stylex.props(styles.root)}>
      <div
        ref={scrollerRef}
        data-testid="photo-filmstrip"
        role="toolbar"
        aria-label={PHOTO_NEIGHBOUR_LABEL}
        aria-orientation="horizontal"
        tabIndex={-1}
        {...stylex.props(styles.scroller)}
        onBlur={(event) => {
          const rail = event.currentTarget;
          const next = event.relatedTarget;
          if (next instanceof Node && rail.contains(next)) return;
          // Moving between rail buttons can blur with a null relatedTarget before the next
          // button focuses. Wait one frame so that handoff does not drop the cursor.
          window.setTimeout(() => {
            if (rail.isConnected && !rail.contains(document.activeElement)) setStripFocused(false);
          }, 0);
        }}
        onKeyDown={(event) => {
          const action = filmstripKeyAction(event, items, cursor);
          if (!action) return;
          event.preventDefault();
          event.stopPropagation();
          if (action.kind === 'move') {
            scrollBehaviorRef.current = filmstripScrollBehavior(reducedMotion, event.repeat);
            setStripFocused(true);
            setCursorKey(action.itemId);
            buttonRefs.current.get(action.itemId)?.focus({ preventScroll: true });
            return;
          }
          if (action.kind === 'activate') {
            onSelect(action.itemId);
            return;
          }
          if (action.kind === 'exit') onReturnToViewport();
        }}
      >
        {items.map((item) => {
          const thumbKey = `${item.itemId}:${item.thumbnailSrc ?? ''}`;
          const showThumb = item.thumbnailSrc !== null && !failedThumbs.has(thumbKey);
          return (
            <button
              key={item.itemId}
              ref={(node) => {
                if (node) buttonRefs.current.set(item.itemId, node);
                else buttonRefs.current.delete(item.itemId);
              }}
              type="button"
              data-testid="photo-filmstrip-item"
              data-layout-index={item.layoutIndex}
              data-selected={item.selected ? 'true' : 'false'}
              data-thumbnail={showThumb ? 'image' : 'name'}
              aria-current={item.selected ? 'true' : undefined}
              aria-label={item.fileName}
              title={item.fileName}
              tabIndex={item.itemId === cursor ? 0 : -1}
              {...stylex.props(styles.item, item.selected && styles.selected, showThumb && styles.thumbCell)}
              onFocus={() => setStripFocused(true)}
              onMouseDown={(event) => event.preventDefault()}
              onClick={(event) => {
                event.stopPropagation();
                setCursorKey(item.itemId);
                onSelect(item.itemId);
              }}
            >
              {showThumb ? (
                <img
                  alt=""
                  src={item.thumbnailSrc ?? undefined}
                  draggable={false}
                  data-testid="photo-filmstrip-thumb"
                  {...stylex.props(styles.thumb)}
                  onError={() => {
                    setFailedThumbs((current) => {
                      if (current.has(thumbKey)) return current;
                      const next = new Set(current);
                      next.add(thumbKey);
                      return next;
                    });
                  }}
                />
              ) : (
                item.fileName
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
}
