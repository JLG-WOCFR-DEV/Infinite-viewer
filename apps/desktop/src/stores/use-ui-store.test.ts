import { beforeEach, describe, expect, it } from 'vitest';

import { parseInterfaceMode, useUiStore } from './use-ui-store';

describe('UI store', () => {
  beforeEach(() => {
    useUiStore.setState({
      interfaceMode: 'gallery',
      layoutMode: 'grid',
      browseLayoutMode: 'grid',
      focusReturnMode: 'grid',
      sidebarVisible: true,
      inspectorVisible: true,
      diagnosticConsoleOpen: false,
    });
  });

  it('keeps the technical journal closed on first use', () => {
    expect(useUiStore.getState().diagnosticConsoleOpen).toBe(false);
  });

  it('falls back to the gallery interface for unknown persisted values', () => {
    expect(parseInterfaceMode('spatial')).toBe('spatial');
    expect(parseInterfaceMode('gallery')).toBe('gallery');
    expect(parseInterfaceMode('atlas')).toBe('gallery');
    expect(parseInterfaceMode(null)).toBe('gallery');
  });

  it('switches chrome without changing the active viewer layout or panels', () => {
    useUiStore.getState().toggleInterfaceMode();
    expect(useUiStore.getState()).toMatchObject({
      interfaceMode: 'spatial',
      layoutMode: 'grid',
      sidebarVisible: true,
      inspectorVisible: true,
    });

    useUiStore.getState().toggleInterfaceMode();
    expect(useUiStore.getState().interfaceMode).toBe('gallery');
  });

  it('returns from Compare and standalone Focus to the last browsing layout', () => {
    useUiStore.getState().setLayoutMode('canvas');
    useUiStore.getState().enterCompare();
    expect(useUiStore.getState()).toMatchObject({ layoutMode: 'compare', browseLayoutMode: 'canvas' });

    useUiStore.getState().exitCompare();
    useUiStore.getState().enterFocus();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'focus',
      browseLayoutMode: 'canvas',
      focusReturnMode: 'canvas',
    });
    useUiStore.getState().exitFocus();
    expect(useUiStore.getState().layoutMode).toBe('canvas');

    useUiStore.getState().enterCompare();
    useUiStore.getState().exitCompare();
    expect(useUiStore.getState().layoutMode).toBe('canvas');
  });

  it('returns a focused comparison to the same comparison board', () => {
    useUiStore.getState().setLayoutMode('canvas');
    useUiStore.getState().enterCompare();
    useUiStore.getState().enterFocus();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'focus',
      browseLayoutMode: 'canvas',
      focusReturnMode: 'compare',
    });

    useUiStore.getState().exitFocus();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'compare',
      browseLayoutMode: 'canvas',
    });
    useUiStore.getState().exitCompare();
    expect(useUiStore.getState().layoutMode).toBe('canvas');
  });
});
