import type { BrowseSort, LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { FOCUS_FIT_MARGIN_CSS, FOCUS_FIT_MARGIN_IMMERSIVE_CSS } from '@infinite-viewer/contracts';
import { create } from 'zustand';

import {
  DEFAULT_PHOTO_BACKGROUND,
  parsePhotoBackground,
  type PhotoBackground,
} from '../photo-background-model';
import {
  DEFAULT_SLIDESHOW_INTERVAL_MS,
  parseSlideshowInterval,
  type SlideshowIntervalMs,
} from '../slideshow-model';
import { parseBrowseSortByRoot } from '../browse-sort-model';
import { wheelActionPreference, type WheelAction } from '../wheel-action-model';
import {
  DEFAULT_SHORTCUT_BINDINGS,
  EDITABLE_SHORTCUT_ACTIONS,
  normalizeStoredShortcut,
  type EditableShortcutAction,
  type ShortcutBindings,
} from '../shortcut-bindings';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;
type FocusReturnMode = BrowseLayoutMode | 'compare';
export type FocusSession = 'none' | 'preview' | 'persistent';
export type FocusInspect = 'fit' | 'fill' | 'actual';
export type InterfaceMode = 'gallery' | 'spatial';
export type ThemeStyle = 'macos' | 'shadcn';
export type ChromePreset = 'minimal' | 'imageOnly' | 'balanced';
export type FontFamilyPreset = 'geist' | 'system' | 'humanist' | 'mono';

export const FONT_FAMILY_STACKS: Readonly<Record<FontFamilyPreset, string>> = {
  geist:
    "'Geist', 'Inter', ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif",
  system: "system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif",
  humanist: "'Avenir Next', 'Avenir', 'Segoe UI Variable', 'Segoe UI', system-ui, sans-serif",
  mono: "'Geist Mono', ui-monospace, 'SFMono-Regular', 'Cascadia Code', Consolas, monospace",
};

export const MIN_FONT_SCALE = 0.9;
export const MAX_FONT_SCALE = 1.3;

const INTERFACE_MODE_STORAGE_KEY = 'infinite-viewer.interface-mode';
const UI_PREFERENCES_STORAGE_KEY = 'infinite-viewer.ui-preferences.v1';

export interface UiPreferences {
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly fontFamily: FontFamilyPreset;
  readonly fontScale: number;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly toolbarVisible: boolean;
  readonly statusBarVisible: boolean;
  readonly spatialDockVisible: boolean;
  readonly collectionsVisible: boolean;
  readonly favoritesVisible: boolean;
  readonly editingControlsVisible: boolean;
  readonly rotationControlsVisible: boolean;
  readonly zoomControlsVisible: boolean;
  readonly zoomSensitivity: number;
  /** Plain mouse wheel in Photo, Compare and Canvas. Grid scrolling stays independent. */
  readonly wheelAction: WheelAction;
  readonly gridTargetHeight: number;
  readonly keepView: boolean;
  readonly wrapFolder: boolean;
  readonly slideshowIntervalMs: SlideshowIntervalMs;
  readonly slideshowShuffle: boolean;
  readonly photoCounterVisible: boolean;
  readonly photoFilmstripVisible: boolean;
  readonly autoHidePhotoControls: boolean;
  readonly photoBackground: PhotoBackground;
  /** Let Ajuster enlarge a photo smaller than the viewport beyond 100 %. Off keeps it at 100 %. */
  readonly fitUpscaleSmall: boolean;
  readonly previewCacheBudgetMib: PreviewCacheBudgetMib;
  readonly shortcutBindings: ShortcutBindings;
  readonly browseSortByRoot: Readonly<Record<string, BrowseSort>>;
}

type ChromePreferences = Pick<
  UiPreferences,
  | 'sidebarVisible'
  | 'inspectorVisible'
  | 'toolbarVisible'
  | 'statusBarVisible'
  | 'spatialDockVisible'
  | 'collectionsVisible'
  | 'favoritesVisible'
  | 'editingControlsVisible'
  | 'rotationControlsVisible'
  | 'zoomControlsVisible'
>;

export const CHROME_PRESETS: Readonly<Record<ChromePreset, ChromePreferences>> = {
  minimal: {
    sidebarVisible: true,
    inspectorVisible: false,
    toolbarVisible: true,
    statusBarVisible: false,
    spatialDockVisible: true,
    collectionsVisible: true,
    favoritesVisible: false,
    editingControlsVisible: false,
    rotationControlsVisible: true,
    zoomControlsVisible: false,
  },
  imageOnly: {
    sidebarVisible: false,
    inspectorVisible: false,
    toolbarVisible: false,
    statusBarVisible: false,
    spatialDockVisible: false,
    collectionsVisible: false,
    favoritesVisible: false,
    editingControlsVisible: false,
    rotationControlsVisible: false,
    zoomControlsVisible: false,
  },
  balanced: {
    sidebarVisible: true,
    inspectorVisible: true,
    toolbarVisible: true,
    statusBarVisible: true,
    spatialDockVisible: true,
    collectionsVisible: true,
    favoritesVisible: true,
    editingControlsVisible: true,
    rotationControlsVisible: true,
    zoomControlsVisible: true,
  },
};

export function chromePresetIsActive(preferences: UiPreferences, preset: ChromePreset): boolean {
  return Object.entries(CHROME_PRESETS[preset]).every(
    ([key, value]) => Reflect.get(preferences, key) === value,
  );
}

export const MIN_GRID_TARGET_HEIGHT = 64;
export const MAX_GRID_TARGET_HEIGHT = 512;
export const DEFAULT_GRID_TARGET_HEIGHT = 164;

export const PREVIEW_CACHE_BUDGET_MIB = [512, 2048, 8192] as const;
export type PreviewCacheBudgetMib = (typeof PREVIEW_CACHE_BUDGET_MIB)[number];
export const DEFAULT_PREVIEW_CACHE_BUDGET_MIB: PreviewCacheBudgetMib = 2048;
export const MIB_IN_BYTES = 1024 * 1024;

export function previewCacheBudgetBytes(budgetMib: PreviewCacheBudgetMib): number {
  return budgetMib * MIB_IN_BYTES;
}

export const DEFAULT_UI_PREFERENCES: UiPreferences = {
  interfaceMode: 'gallery',
  theme: 'dark',
  themeStyle: 'macos',
  fontFamily: 'system',
  fontScale: 1,
  ...CHROME_PRESETS.minimal,
  zoomSensitivity: 1,
  wheelAction: 'zoom',
  gridTargetHeight: DEFAULT_GRID_TARGET_HEIGHT,
  keepView: false,
  wrapFolder: false,
  slideshowIntervalMs: DEFAULT_SLIDESHOW_INTERVAL_MS,
  slideshowShuffle: false,
  photoCounterVisible: true,
  photoFilmstripVisible: true,
  autoHidePhotoControls: false,
  photoBackground: DEFAULT_PHOTO_BACKGROUND,
  fitUpscaleSmall: false,
  previewCacheBudgetMib: DEFAULT_PREVIEW_CACHE_BUDGET_MIB,
  shortcutBindings: DEFAULT_SHORTCUT_BINDINGS,
  browseSortByRoot: {},
};

/**
 * CSS margin Ajuster keeps around the photo. The photo touches the viewport edges only when no
 * horizontal chrome bar frames it, so a bare window shows the largest possible image.
 */
export function focusFitMarginCss(
  chrome: Pick<UiPreferences, 'toolbarVisible' | 'statusBarVisible'>,
): number {
  return chrome.toolbarVisible || chrome.statusBarVisible
    ? FOCUS_FIT_MARGIN_CSS
    : FOCUS_FIT_MARGIN_IMMERSIVE_CSS;
}

export function parseInterfaceMode(value: string | null): InterfaceMode {
  return value === 'spatial' ? 'spatial' : 'gallery';
}

function previewCacheBudgetPreference(value: unknown): PreviewCacheBudgetMib {
  return PREVIEW_CACHE_BUDGET_MIB.find((budget) => budget === value) ?? DEFAULT_PREVIEW_CACHE_BUDGET_MIB;
}

function booleanPreference(value: unknown, fallback: boolean): boolean {
  return typeof value === 'boolean' ? value : fallback;
}

function fontFamilyPreference(value: unknown): FontFamilyPreset {
  return value === 'geist' || value === 'system' || value === 'humanist' || value === 'mono'
    ? value
    : DEFAULT_UI_PREFERENCES.fontFamily;
}

function parsedShortcutBindings(value: unknown): ShortcutBindings {
  if (!value || typeof value !== 'object') return DEFAULT_SHORTCUT_BINDINGS;
  const parsed = { ...DEFAULT_SHORTCUT_BINDINGS };
  for (const action of EDITABLE_SHORTCUT_ACTIONS) {
    const candidate = Reflect.get(value, action);
    if (typeof candidate === 'string' && candidate.length > 0 && candidate.length <= 40) {
      parsed[action] = normalizeStoredShortcut(candidate) ?? DEFAULT_SHORTCUT_BINDINGS[action];
    }
  }
  // Keep conflicting user choices visible for repair; execution rejects them without erasing other bindings.
  return parsed;
}

export function parseUiPreferences(
  value: string | null,
  legacyInterfaceMode: string | null = null,
): UiPreferences {
  let raw: unknown = null;
  try {
    raw = value ? JSON.parse(value) : null;
  } catch {
    raw = null;
  }
  if (!raw || typeof raw !== 'object') {
    return { ...DEFAULT_UI_PREFERENCES, interfaceMode: parseInterfaceMode(legacyInterfaceMode) };
  }
  const zoomSensitivity = Number(Reflect.get(raw, 'zoomSensitivity'));
  const fontScale = Number(Reflect.get(raw, 'fontScale'));
  const gridTargetHeight = Number(Reflect.get(raw, 'gridTargetHeight'));
  return {
    interfaceMode: parseInterfaceMode(String(Reflect.get(raw, 'interfaceMode') ?? legacyInterfaceMode ?? '')),
    theme: Reflect.get(raw, 'theme') === 'light' ? 'light' : 'dark',
    themeStyle: Reflect.get(raw, 'themeStyle') === 'shadcn' ? 'shadcn' : 'macos',
    fontFamily: fontFamilyPreference(Reflect.get(raw, 'fontFamily')),
    fontScale: Number.isFinite(fontScale)
      ? Math.min(Math.max(fontScale, MIN_FONT_SCALE), MAX_FONT_SCALE)
      : DEFAULT_UI_PREFERENCES.fontScale,
    sidebarVisible: booleanPreference(
      Reflect.get(raw, 'sidebarVisible'),
      DEFAULT_UI_PREFERENCES.sidebarVisible,
    ),
    inspectorVisible: booleanPreference(
      Reflect.get(raw, 'inspectorVisible'),
      DEFAULT_UI_PREFERENCES.inspectorVisible,
    ),
    toolbarVisible: booleanPreference(
      Reflect.get(raw, 'toolbarVisible'),
      DEFAULT_UI_PREFERENCES.toolbarVisible,
    ),
    statusBarVisible: booleanPreference(
      Reflect.get(raw, 'statusBarVisible'),
      DEFAULT_UI_PREFERENCES.statusBarVisible,
    ),
    spatialDockVisible: booleanPreference(
      Reflect.get(raw, 'spatialDockVisible'),
      DEFAULT_UI_PREFERENCES.spatialDockVisible,
    ),
    collectionsVisible: booleanPreference(
      Reflect.get(raw, 'collectionsVisible'),
      DEFAULT_UI_PREFERENCES.collectionsVisible,
    ),
    favoritesVisible: booleanPreference(
      Reflect.get(raw, 'favoritesVisible'),
      DEFAULT_UI_PREFERENCES.favoritesVisible,
    ),
    editingControlsVisible: booleanPreference(
      Reflect.get(raw, 'editingControlsVisible'),
      DEFAULT_UI_PREFERENCES.editingControlsVisible,
    ),
    rotationControlsVisible: booleanPreference(
      Reflect.get(raw, 'rotationControlsVisible'),
      DEFAULT_UI_PREFERENCES.rotationControlsVisible,
    ),
    zoomControlsVisible: booleanPreference(
      Reflect.get(raw, 'zoomControlsVisible'),
      DEFAULT_UI_PREFERENCES.zoomControlsVisible,
    ),
    zoomSensitivity: Number.isFinite(zoomSensitivity)
      ? Math.min(Math.max(zoomSensitivity, 0.5), 2)
      : DEFAULT_UI_PREFERENCES.zoomSensitivity,
    wheelAction: wheelActionPreference(Reflect.get(raw, 'wheelAction')),
    gridTargetHeight: Number.isFinite(gridTargetHeight)
      ? Math.min(Math.max(gridTargetHeight, MIN_GRID_TARGET_HEIGHT), MAX_GRID_TARGET_HEIGHT)
      : DEFAULT_UI_PREFERENCES.gridTargetHeight,
    keepView: booleanPreference(Reflect.get(raw, 'keepView'), DEFAULT_UI_PREFERENCES.keepView),
    wrapFolder: booleanPreference(Reflect.get(raw, 'wrapFolder'), DEFAULT_UI_PREFERENCES.wrapFolder),
    slideshowIntervalMs: parseSlideshowInterval(Reflect.get(raw, 'slideshowIntervalMs')),
    slideshowShuffle: booleanPreference(
      Reflect.get(raw, 'slideshowShuffle'),
      DEFAULT_UI_PREFERENCES.slideshowShuffle,
    ),
    photoCounterVisible: booleanPreference(
      Reflect.get(raw, 'photoCounterVisible'),
      DEFAULT_UI_PREFERENCES.photoCounterVisible,
    ),
    photoFilmstripVisible: booleanPreference(
      Reflect.get(raw, 'photoFilmstripVisible'),
      DEFAULT_UI_PREFERENCES.photoFilmstripVisible,
    ),
    photoBackground: parsePhotoBackground(Reflect.get(raw, 'photoBackground')),
    autoHidePhotoControls: booleanPreference(Reflect.get(raw, 'autoHidePhotoControls'), false),
    fitUpscaleSmall: booleanPreference(
      Reflect.get(raw, 'fitUpscaleSmall'),
      DEFAULT_UI_PREFERENCES.fitUpscaleSmall,
    ),
    previewCacheBudgetMib: previewCacheBudgetPreference(Reflect.get(raw, 'previewCacheBudgetMib')),
    shortcutBindings: parsedShortcutBindings(Reflect.get(raw, 'shortcutBindings')),
    browseSortByRoot: parseBrowseSortByRoot(Reflect.get(raw, 'browseSortByRoot')),
  };
}

function readUiPreferences(): UiPreferences {
  if (typeof window === 'undefined') return DEFAULT_UI_PREFERENCES;
  try {
    return parseUiPreferences(
      window.localStorage.getItem(UI_PREFERENCES_STORAGE_KEY),
      window.localStorage.getItem(INTERFACE_MODE_STORAGE_KEY),
    );
  } catch {
    return DEFAULT_UI_PREFERENCES;
  }
}

const CLOSED_FOCUS_STATE = {
  focusSession: 'none' as const,
  focusInspect: 'fit' as const,
  inspectImmersive: false,
  slideshowPlaying: false,
  photoZen: false,
  pixelGrid: false,
  colorPicker: false,
};

function browseLayoutFrom(state: {
  layoutMode: LayoutMode;
  browseLayoutMode: BrowseLayoutMode;
}): BrowseLayoutMode {
  return state.layoutMode === 'grid' || state.layoutMode === 'canvas'
    ? state.layoutMode
    : state.browseLayoutMode;
}

function writeUiPreferences(preferences: UiPreferences): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(
      UI_PREFERENCES_STORAGE_KEY,
      JSON.stringify({ ...preferences, shortcutBindingsVersion: 2 }),
    );
    window.localStorage.setItem(INTERFACE_MODE_STORAGE_KEY, preferences.interfaceMode);
  } catch {
    // The visual preference remains valid for this session when storage is unavailable.
  }
}

interface UiState extends UiPreferences {
  readonly layoutMode: LayoutMode;
  readonly browseLayoutMode: BrowseLayoutMode;
  readonly focusReturnMode: FocusReturnMode;
  readonly focusSession: FocusSession;
  readonly focusInspect: FocusInspect;
  readonly inspectImmersive: boolean;
  readonly photoZen: boolean;
  readonly pixelGrid: boolean;
  readonly colorPicker: boolean;
  readonly slideshowPlaying: boolean;
  readonly shortcutHelpOpen: boolean;
  readonly commandPaletteOpen: boolean;
  readonly diagnosticConsoleOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly nativeFullscreen: boolean;
  readonly compareLinked: boolean;
  readonly setLayoutMode: (layoutMode: BrowseLayoutMode) => void;
  readonly setInterfaceMode: (interfaceMode: InterfaceMode) => void;
  readonly toggleInterfaceMode: () => void;
  readonly enterCompare: () => void;
  readonly exitCompare: () => void;
  readonly toggleCompareLinked: () => void;
  readonly enterPreview: () => void;
  readonly enterFocus: () => void;
  readonly exitFocus: () => void;
  readonly setFocusInspect: (inspect: FocusInspect) => void;
  readonly togglePhotoZen: () => void;
  readonly togglePixelGrid: () => void;
  readonly toggleColorPicker: () => void;
  readonly setTheme: (theme: ThemeMode) => void;
  readonly updatePreferences: (preferences: Partial<UiPreferences>) => void;
  readonly setShortcutBinding: (action: EditableShortcutAction, shortcut: string) => void;
  readonly applyChromePreset: (preset: ChromePreset) => void;
  readonly resetPreferences: () => void;
  readonly toggleSidebar: () => void;
  readonly toggleInspector: () => void;
  readonly setCommandPaletteOpen: (commandPaletteOpen: boolean) => void;
  readonly setDiagnosticConsoleOpen: (diagnosticConsoleOpen: boolean) => void;
  readonly toggleDiagnosticConsole: () => void;
  readonly setPreferencesOpen: (preferencesOpen: boolean) => void;
  readonly setShortcutHelpOpen: (shortcutHelpOpen: boolean) => void;
  readonly toggleShortcutHelp: () => void;
  readonly setNativeFullscreen: (nativeFullscreen: boolean) => void;
  readonly startSlideshow: () => void;
  readonly stopSlideshow: () => void;
  readonly toggleSlideshow: () => void;
}

function preferencesFromState(state: UiPreferences): UiPreferences {
  return {
    interfaceMode: state.interfaceMode,
    theme: state.theme,
    themeStyle: state.themeStyle,
    fontFamily: state.fontFamily,
    fontScale: state.fontScale,
    sidebarVisible: state.sidebarVisible,
    inspectorVisible: state.inspectorVisible,
    toolbarVisible: state.toolbarVisible,
    statusBarVisible: state.statusBarVisible,
    spatialDockVisible: state.spatialDockVisible,
    collectionsVisible: state.collectionsVisible,
    favoritesVisible: state.favoritesVisible,
    editingControlsVisible: state.editingControlsVisible,
    rotationControlsVisible: state.rotationControlsVisible,
    zoomControlsVisible: state.zoomControlsVisible,
    zoomSensitivity: state.zoomSensitivity,
    wheelAction: state.wheelAction,
    gridTargetHeight: state.gridTargetHeight,
    keepView: state.keepView,
    wrapFolder: state.wrapFolder,
    slideshowIntervalMs: state.slideshowIntervalMs,
    slideshowShuffle: state.slideshowShuffle,
    photoCounterVisible: state.photoCounterVisible,
    photoFilmstripVisible: state.photoFilmstripVisible,
    autoHidePhotoControls: state.autoHidePhotoControls,
    photoBackground: state.photoBackground,
    fitUpscaleSmall: state.fitUpscaleSmall,
    previewCacheBudgetMib: state.previewCacheBudgetMib,
    shortcutBindings: state.shortcutBindings,
    browseSortByRoot: state.browseSortByRoot,
  };
}

const initialPreferences = readUiPreferences();

export const useUiStore = create<UiState>((set, get) => ({
  ...initialPreferences,
  layoutMode: 'grid',
  browseLayoutMode: 'grid',
  focusReturnMode: 'grid',
  ...CLOSED_FOCUS_STATE,
  commandPaletteOpen: false,
  diagnosticConsoleOpen: false,
  preferencesOpen: false,
  shortcutHelpOpen: false,
  nativeFullscreen: false,
  compareLinked: true,
  setLayoutMode: (layoutMode) =>
    set({ layoutMode, browseLayoutMode: layoutMode, focusReturnMode: layoutMode, ...CLOSED_FOCUS_STATE }),
  setInterfaceMode: (interfaceMode) =>
    set((state) => {
      writeUiPreferences({ ...preferencesFromState(state), interfaceMode });
      return { interfaceMode };
    }),
  toggleInterfaceMode: () =>
    set((state) => {
      const interfaceMode = state.interfaceMode === 'gallery' ? 'spatial' : 'gallery';
      writeUiPreferences({ ...preferencesFromState(state), interfaceMode });
      return { interfaceMode };
    }),
  enterCompare: () =>
    set((state) => ({
      layoutMode: 'compare',
      browseLayoutMode: browseLayoutFrom(state),
      ...CLOSED_FOCUS_STATE,
    })),
  exitCompare: () => set((state) => ({ layoutMode: state.browseLayoutMode, ...CLOSED_FOCUS_STATE })),
  toggleCompareLinked: () => set((state) => ({ compareLinked: !state.compareLinked })),
  enterPreview: () =>
    set((state) => ({
      layoutMode: 'focus',
      focusSession: 'preview',
      focusInspect: 'fit',
      inspectImmersive: false,
      slideshowPlaying: false,
      focusReturnMode: state.layoutMode === 'compare' ? 'compare' : state.browseLayoutMode,
      browseLayoutMode: browseLayoutFrom(state),
    })),
  enterFocus: () =>
    set((state) => ({
      layoutMode: 'focus',
      focusSession: 'persistent',
      focusInspect: state.layoutMode === 'focus' ? state.focusInspect : 'fit',
      inspectImmersive: state.layoutMode === 'focus' ? state.inspectImmersive : false,
      focusReturnMode: state.layoutMode === 'compare' ? 'compare' : state.browseLayoutMode,
      browseLayoutMode: browseLayoutFrom(state),
    })),
  exitFocus: () =>
    set((state) => ({
      layoutMode: state.focusReturnMode,
      ...CLOSED_FOCUS_STATE,
    })),
  setFocusInspect: (focusInspect) =>
    set({
      focusInspect,
      inspectImmersive: focusInspect === 'actual',
    }),
  togglePixelGrid: () => set((state) => ({ pixelGrid: !state.pixelGrid })),
  toggleColorPicker: () => set((state) => ({ colorPicker: !state.colorPicker })),
  togglePhotoZen: () =>
    set((state) => {
      if (state.layoutMode !== 'focus') return {};
      return state.inspectImmersive
        ? { inspectImmersive: false, photoZen: false }
        : { photoZen: !state.photoZen };
    }),
  setTheme: (theme) =>
    set((state) => {
      writeUiPreferences({ ...preferencesFromState(state), theme });
      return { theme };
    }),
  updatePreferences: (preferences) =>
    set((state) => {
      writeUiPreferences({ ...preferencesFromState(state), ...preferences });
      return preferences;
    }),
  setShortcutBinding: (action, shortcut) =>
    set((state) => {
      const shortcutBindings = { ...state.shortcutBindings, [action]: shortcut };
      writeUiPreferences({ ...preferencesFromState(state), shortcutBindings });
      return { shortcutBindings };
    }),
  applyChromePreset: (preset) =>
    set((state) => {
      const chrome = CHROME_PRESETS[preset];
      writeUiPreferences({ ...preferencesFromState(state), ...chrome });
      return chrome;
    }),
  resetPreferences: () =>
    set(() => {
      writeUiPreferences(DEFAULT_UI_PREFERENCES);
      return DEFAULT_UI_PREFERENCES;
    }),
  toggleSidebar: () =>
    set((state) => {
      const sidebarVisible = !state.sidebarVisible;
      writeUiPreferences({ ...preferencesFromState(state), sidebarVisible });
      return { sidebarVisible };
    }),
  toggleInspector: () =>
    set((state) => {
      const inspectorVisible = !state.inspectorVisible;
      writeUiPreferences({ ...preferencesFromState(state), inspectorVisible });
      return { inspectorVisible };
    }),
  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setDiagnosticConsoleOpen: (diagnosticConsoleOpen) => set({ diagnosticConsoleOpen }),
  toggleDiagnosticConsole: () => set((state) => ({ diagnosticConsoleOpen: !state.diagnosticConsoleOpen })),
  setPreferencesOpen: (preferencesOpen) => set({ preferencesOpen }),
  setShortcutHelpOpen: (shortcutHelpOpen) => set({ shortcutHelpOpen }),
  toggleShortcutHelp: () => set((state) => ({ shortcutHelpOpen: !state.shortcutHelpOpen })),
  setNativeFullscreen: (nativeFullscreen) => set({ nativeFullscreen }),
  startSlideshow: () =>
    set((state) => {
      if (state.layoutMode === 'compare') return {};
      if (state.layoutMode === 'focus') return { slideshowPlaying: true };
      return {
        slideshowPlaying: true,
        layoutMode: 'focus',
        focusSession: 'persistent',
        focusInspect: 'fit',
        inspectImmersive: false,
        focusReturnMode: state.browseLayoutMode,
        browseLayoutMode: browseLayoutFrom(state),
      };
    }),
  stopSlideshow: () => set({ slideshowPlaying: false }),
  toggleSlideshow: () => {
    if (get().slideshowPlaying) {
      set({ slideshowPlaying: false });
      return;
    }
    get().startSlideshow();
  },
}));
