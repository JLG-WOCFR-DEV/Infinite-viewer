import { beforeEach, describe, expect, it } from 'vitest';

import {
  DEFAULT_UI_PREFERENCES,
  focusFitMarginCss,
  parseInterfaceMode,
  parseUiPreferences,
  useUiStore,
} from './use-ui-store';

describe('UI store', () => {
  beforeEach(() => {
    useUiStore.setState({
      ...DEFAULT_UI_PREFERENCES,
      interfaceMode: 'gallery',
      layoutMode: 'grid',
      browseLayoutMode: 'grid',
      focusReturnMode: 'grid',
      focusSession: 'none',
      focusInspect: 'fit',
      inspectImmersive: false,
      photoZen: false,
      slideshowPlaying: false,
      shortcutHelpOpen: false,
      sidebarVisible: true,
      inspectorVisible: true,
      diagnosticConsoleOpen: false,
      compareLinked: true,
    });
  });

  it('toggles Photo image-only without overwriting preferences or the inspect scale', () => {
    useUiStore.getState().enterFocus();
    useUiStore.getState().setFocusInspect('fill');
    const chrome = useUiStore.getState().toolbarVisible;
    useUiStore.getState().togglePhotoZen();
    expect(useUiStore.getState()).toMatchObject({
      photoZen: true,
      focusInspect: 'fill',
      toolbarVisible: chrome,
    });
    useUiStore.getState().togglePhotoZen();
    expect(useUiStore.getState()).toMatchObject({
      photoZen: false,
      focusInspect: 'fill',
      toolbarVisible: chrome,
    });
    useUiStore.getState().togglePhotoZen();
    useUiStore.getState().exitFocus();
    expect(useUiStore.getState().photoZen).toBe(false);
    useUiStore.getState().togglePhotoZen();
    expect(useUiStore.getState().photoZen).toBe(false);
  });

  it('restores chrome from 100 % without changing the zoom mode', () => {
    useUiStore.getState().enterFocus();
    useUiStore.getState().setFocusInspect('actual');
    useUiStore.getState().togglePhotoZen();
    expect(useUiStore.getState()).toMatchObject({
      photoZen: false,
      inspectImmersive: false,
      focusInspect: 'actual',
    });
  });

  it('starts compare with one shared detail and toggles the link without writing preferences', () => {
    expect(useUiStore.getState().compareLinked).toBe(true);
    useUiStore.getState().toggleCompareLinked();
    expect(useUiStore.getState().compareLinked).toBe(false);
    expect(useUiStore.getState().keepView).toBe(DEFAULT_UI_PREFERENCES.keepView);
  });

  it('keeps the technical journal closed on first use', () => {
    expect(useUiStore.getState().diagnosticConsoleOpen).toBe(false);
  });

  it('preserves unrelated custom shortcuts when a persisted binding conflicts', () => {
    const parsed = parseUiPreferences(
      JSON.stringify({
        shortcutBindings: { ...DEFAULT_UI_PREFERENCES.shortcutBindings, zoomIn: 'f', enterFocus: 'v' },
      }),
    );
    expect(parsed.shortcutBindings.enterFocus).toBe('v');
    expect(parsed.shortcutBindings.zoomIn).toBe('f');
  });

  it('migrates legacy chords independently and is idempotent on version 2', () => {
    const legacy = JSON.stringify({
      shortcutBindings: {
        enterFocus: 'V',
        rotateClockwise: 'SHIFT+PRIMARY+R',
        zoomIn: 'primary+shift++',
        nextImage: 'malformed+key',
      },
    });
    const parsed = parseUiPreferences(legacy);
    expect(parsed.shortcutBindings).toMatchObject({
      enterFocus: 'v',
      rotateClockwise: 'primary+shift+r',
      zoomIn: 'primary++',
      nextImage: 'arrowright',
    });
    expect(parseUiPreferences(JSON.stringify({ ...parsed, shortcutBindingsVersion: 2 }))).toEqual(parsed);
  });

  it('starts with the practical minimal chrome preset', () => {
    expect(DEFAULT_UI_PREFERENCES).toMatchObject({
      toolbarVisible: true,
      sidebarVisible: true,
      inspectorVisible: false,
      statusBarVisible: false,
      zoomControlsVisible: false,
    });
  });

  it('falls back to the gallery interface for unknown persisted values', () => {
    expect(parseInterfaceMode('spatial')).toBe('spatial');
    expect(parseInterfaceMode('gallery')).toBe('gallery');
    expect(parseInterfaceMode('atlas')).toBe('gallery');
    expect(parseInterfaceMode(null)).toBe('gallery');
  });

  it('recovers bounded persisted preferences without trusting malformed values', () => {
    const parsed = parseUiPreferences(
      JSON.stringify({
        interfaceMode: 'spatial',
        theme: 'light',
        themeStyle: 'shadcn',
        fontFamily: 'humanist',
        fontScale: 99,
        toolbarVisible: false,
        zoomSensitivity: 99,
        shortcutBindings: { ...DEFAULT_UI_PREFERENCES.shortcutBindings, zoomIn: 'f' },
      }),
    );

    expect(parsed).toMatchObject({
      interfaceMode: 'spatial',
      theme: 'light',
      themeStyle: 'shadcn',
      fontFamily: 'humanist',
      fontScale: 1.3,
      toolbarVisible: false,
      zoomSensitivity: 2,
      gridTargetHeight: 164,
    });
    expect(parsed.shortcutBindings).toEqual({ ...DEFAULT_UI_PREFERENCES.shortcutBindings, zoomIn: 'f' });
    expect(
      parseUiPreferences(
        JSON.stringify({
          browseSortByRoot: {
            '00000000-0000-4000-8000-000000000001': { field: 'captured', direction: 'desc' },
          },
        }),
      ).browseSortByRoot,
    ).toEqual({
      '00000000-0000-4000-8000-000000000001': { field: 'captured', direction: 'desc' },
    });
  });

  it('clamps persisted grid thumbnail density without touching canvas zoom', () => {
    expect(parseUiPreferences(JSON.stringify({ gridTargetHeight: 12 })).gridTargetHeight).toBe(64);
    expect(parseUiPreferences(JSON.stringify({ gridTargetHeight: 900 })).gridTargetHeight).toBe(512);
    expect(parseUiPreferences(JSON.stringify({ gridTargetHeight: 200 })).gridTargetHeight).toBe(200);
  });

  it('defaults Photo wrap and keep-zoom off, and shows the n/N counter', () => {
    expect(parseUiPreferences(null)).toMatchObject({
      keepView: false,
      wrapFolder: false,
      slideshowIntervalMs: 3000,
      slideshowShuffle: false,
      photoCounterVisible: true,
      photoFilmstripVisible: true,
      photoBackground: 'theme',
      previewCacheBudgetMib: 2048,
    });
    expect(
      parseUiPreferences(
        JSON.stringify({
          keepView: true,
          wrapFolder: true,
          slideshowIntervalMs: 5000,
          slideshowShuffle: true,
          photoCounterVisible: false,
          photoFilmstripVisible: false,
          photoBackground: 'checker',
        }),
      ),
    ).toMatchObject({
      keepView: true,
      wrapFolder: true,
      slideshowIntervalMs: 5000,
      slideshowShuffle: true,
      photoCounterVisible: false,
      photoFilmstripVisible: false,
      photoBackground: 'checker',
    });
  });

  it('starts a Photo slideshow from the grid and stops it when leaving Photo', () => {
    useUiStore.getState().startSlideshow();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'focus',
      focusSession: 'persistent',
      slideshowPlaying: true,
    });
    useUiStore.getState().toggleSlideshow();
    expect(useUiStore.getState().slideshowPlaying).toBe(false);
    useUiStore.getState().startSlideshow();
    useUiStore.getState().exitFocus();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'grid',
      slideshowPlaying: false,
    });
  });

  it('keeps shortcut help in the session and out of persisted preferences', () => {
    useUiStore.getState().toggleShortcutHelp();
    expect(useUiStore.getState().shortcutHelpOpen).toBe(true);
    useUiStore.getState().setShortcutHelpOpen(false);
    expect(useUiStore.getState().shortcutHelpOpen).toBe(false);
    expect(parseUiPreferences(JSON.stringify({ shortcutHelpOpen: true }))).not.toMatchObject({
      shortcutHelpOpen: true,
    });
  });

  it('keeps Ajuster at 100 % for small photos unless the user opts into upscaling', () => {
    expect(parseUiPreferences(null).wheelAction).toBe('zoom');
    expect(parseUiPreferences(JSON.stringify({ wheelAction: 'scroll' })).wheelAction).toBe('scroll');
    expect(parseUiPreferences(JSON.stringify({ wheelAction: 'next' })).wheelAction).toBe('zoom');
    expect(parseUiPreferences(null).fitUpscaleSmall).toBe(false);
    expect(parseUiPreferences(JSON.stringify({ fitUpscaleSmall: true })).fitUpscaleSmall).toBe(true);
    expect(parseUiPreferences(JSON.stringify({ fitUpscaleSmall: 'yes' })).fitUpscaleSmall).toBe(false);
  });

  it('drops the Ajuster margin only when no horizontal chrome bar frames the photo', () => {
    expect(focusFitMarginCss({ toolbarVisible: true, statusBarVisible: false })).toBe(16);
    expect(focusFitMarginCss({ toolbarVisible: false, statusBarVisible: true })).toBe(16);
    expect(focusFitMarginCss({ toolbarVisible: false, statusBarVisible: false })).toBe(0);
    expect(focusFitMarginCss(DEFAULT_UI_PREFERENCES)).toBe(16);
  });

  it('accepts only the 512 MiB, 2 GiB and 8 GiB preview cache budgets', () => {
    expect(parseUiPreferences(null).previewCacheBudgetMib).toBe(2048);
    expect(parseUiPreferences(JSON.stringify({ previewCacheBudgetMib: 512 })).previewCacheBudgetMib).toBe(
      512,
    );
    expect(parseUiPreferences(JSON.stringify({ previewCacheBudgetMib: 8192 })).previewCacheBudgetMib).toBe(
      8192,
    );
    expect(parseUiPreferences(JSON.stringify({ previewCacheBudgetMib: 4096 })).previewCacheBudgetMib).toBe(
      2048,
    );
    expect(parseUiPreferences(JSON.stringify({ previewCacheBudgetMib: '2gb' })).previewCacheBudgetMib).toBe(
      2048,
    );
  });

  it('falls back to a safe font and clamps undersized persisted text', () => {
    const parsed = parseUiPreferences(JSON.stringify({ fontFamily: 'comic-sans', fontScale: -4 }));

    expect(parsed).toMatchObject({ fontFamily: 'system', fontScale: 0.9 });
  });

  it('uses system typography for new preferences and preserves every explicit font choice', () => {
    expect(parseUiPreferences(null).fontFamily).toBe('system');
    expect(parseUiPreferences('{}').fontFamily).toBe('system');
    for (const fontFamily of ['geist', 'system', 'humanist', 'mono']) {
      expect(parseUiPreferences(JSON.stringify({ fontFamily })).fontFamily).toBe(fontFamily);
    }
  });

  it('applies minimal, image-only and complete chrome presets atomically', () => {
    useUiStore.getState().applyChromePreset('minimal');
    expect(useUiStore.getState()).toMatchObject({
      toolbarVisible: true,
      statusBarVisible: false,
      sidebarVisible: true,
      inspectorVisible: false,
      spatialDockVisible: true,
      zoomControlsVisible: false,
    });

    useUiStore.getState().applyChromePreset('imageOnly');
    expect(useUiStore.getState()).toMatchObject({
      toolbarVisible: false,
      statusBarVisible: false,
      sidebarVisible: false,
      inspectorVisible: false,
      spatialDockVisible: false,
      zoomControlsVisible: false,
    });

    useUiStore.getState().applyChromePreset('balanced');
    expect(useUiStore.getState()).toMatchObject({
      toolbarVisible: true,
      statusBarVisible: true,
      sidebarVisible: true,
      inspectorVisible: true,
      spatialDockVisible: true,
      zoomControlsVisible: true,
    });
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

  it('keeps a Space preview distinct from persistent Focus and 100% inspection', () => {
    useUiStore.getState().setLayoutMode('grid');
    useUiStore.getState().enterPreview();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'focus',
      focusSession: 'preview',
      focusInspect: 'fit',
      inspectImmersive: false,
      focusReturnMode: 'grid',
    });

    useUiStore.getState().enterFocus();
    expect(useUiStore.getState().focusSession).toBe('persistent');

    useUiStore.getState().setFocusInspect('actual');
    expect(useUiStore.getState()).toMatchObject({
      focusInspect: 'actual',
      inspectImmersive: true,
      layoutMode: 'focus',
    });

    useUiStore.getState().exitFocus();
    expect(useUiStore.getState()).toMatchObject({
      layoutMode: 'grid',
      focusSession: 'none',
      focusInspect: 'fit',
      inspectImmersive: false,
    });
  });
});
