import { chromeMetrics, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';

export const librarySidebarStyles = stylex.create({
  root: {
    display: 'flex',
    flexDirection: 'column',
    gap: chromeMetrics.sectionGap,
    paddingBlock: chromeMetrics.sectionPadding,
    minWidth: 0,
    minHeight: 0,
    overflowX: 'hidden',
    overflowY: 'auto',
    borderRight: 0,
    backgroundColor: viewerTokens.chrome,
    transition: 'opacity 120ms ease',
  },
  hidden: {
    opacity: 0,
    pointerEvents: 'none',
  },
  spatialRoot: {
    backgroundColor: viewerTokens.chrome,
  },
  section: {
    paddingInline: chromeMetrics.sectionPadding,
    flexShrink: 0,
  },
  spatialSection: {
    padding: '10px 8px 6px',
  },
  sectionLabel: {
    margin: '0 8px 8px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 600,
  },
  navList: {
    display: 'grid',
    gap: 2,
  },
  collectionRow: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 28px',
    gap: 2,
  },
  collectionAction: {
    width: 28,
    height: chromeMetrics.controlSize,
    display: 'grid',
    placeItems: 'center',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: -2,
    },
    ':disabled': {
      cursor: 'default',
      opacity: 0.38,
    },
  },
  navItem: {
    height: chromeMetrics.controlSize,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    textAlign: 'left',
    cursor: 'pointer',
    ':disabled': {
      cursor: 'default',
      opacity: 0.58,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: -2,
    },
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
  },
  activeItem: {
    backgroundColor: viewerTokens.surfaceSelected,
    color: viewerTokens.text,
    fontWeight: 650,
  },
  count: {
    marginLeft: 'auto',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeCaption,
    fontVariantNumeric: 'tabular-nums',
  },
  activeMarker: {
    width: 5,
    height: 5,
    flex: '0 0 auto',
    borderRadius: 999,
    backgroundColor: viewerTokens.accent,
  },
  sourceIcon: {
    flex: '0 0 auto',
  },
  sourcePath: {
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  sourceStatus: {
    display: 'block',
    margin: '6px 8px 4px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.35,
  },
  sourceError: {
    color: viewerTokens.danger,
  },
  collectionFooter: {
    display: 'flex',
    alignItems: 'center',
    gap: 4,
    marginTop: 7,
  },
  textAction: {
    minHeight: 26,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 5,
    padding: '0 7px',
    border: 0,
    borderRadius: 5,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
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
      cursor: 'default',
      opacity: 0.45,
    },
  },
  dangerAction: {
    color: viewerTokens.danger,
  },
  createForm: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 28px 28px',
    gap: 3,
    marginTop: 7,
  },
  createInput: {
    minWidth: 0,
    height: 28,
    padding: '0 7px',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: 5,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeLabel,
    outline: 'none',
    ':focus': {
      borderColor: viewerTokens.focus,
      boxShadow: `0 0 0 1px ${viewerTokens.focus}`,
    },
  },
});
