import { describe, expect, it, vi } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { usePaletteCommands, type UsePaletteCommandsOptions } from './use-palette-commands';

vi.mock('react', () => ({
  useMemo: <T>(factory: () => T) => factory(),
}));

function options(overrides: Partial<UsePaletteCommandsOptions> = {}): UsePaletteCommandsOptions {
  return {
    query: '',
    layoutMode: 'grid',
    interfaceMode: 'gallery',
    theme: 'dark',
    sidebarVisible: true,
    inspectorVisible: false,
    slideshowPlaying: false,
    photoZen: false,
    photoFilmstripVisible: true,
    photoBackground: 'theme',
    diagnosticConsoleOpen: false,
    nativeFullscreen: false,
    renameActive: false,
    rootAvailable: false,
    selectedCount: 0,
    shortcutBindings: DEFAULT_SHORTCUT_BINDINGS,
    onOpenFolder: vi.fn<() => void>(),
    onOpenImage: vi.fn<() => void>(),
    onOpenSamples: vi.fn<() => void>(),
    onRestartMediaWorker: vi.fn<() => void>(),
    onSetLayoutMode: vi.fn<() => void>(),
    onSetInterfaceMode: vi.fn<() => void>(),
    onEnterCompare: vi.fn<() => void>(),
    onExitCompare: vi.fn<() => void>(),
    onEnterFocus: vi.fn<() => void>(),
    onExitFocus: vi.fn<() => void>(),
    onSelectAll: vi.fn<() => void>(),
    onOpenRename: vi.fn<() => void>(),
    onResetCamera: vi.fn<() => void>(),
    onFocusActualSize: vi.fn<() => void>(),
    onFocusFill: vi.fn<() => void>(),
    onStartCrop: vi.fn<() => void>(),
    onTogglePhotoZen: vi.fn<() => void>(),
    onRotate: vi.fn<() => void>(),
    onSetCrop: vi.fn<() => void>(),
    onToggleSidebar: vi.fn<() => void>(),
    onToggleInspector: vi.fn<() => void>(),
    onSetTheme: vi.fn<() => void>(),
    onToggleDiagnosticConsole: vi.fn<() => void>(),
    onToggleNativeFullscreen: vi.fn<() => void>(),
    onRevealInFileManager: vi.fn<() => void>(),
    onCopySelectionPath: vi.fn<() => void>(),
    onOpenDefault: vi.fn<() => void>(),
    onOpenWith: vi.fn<() => void>(),
    onMoveToTrash: vi.fn<() => void>(),
    onUndoTrash: vi.fn<() => void>(),
    onToggleSlideshow: vi.fn<() => void>(),
    onToggleShortcutHelp: vi.fn<() => void>(),
    onTogglePhotoFilmstrip: vi.fn<() => void>(),
    onCyclePhotoBackground: vi.fn<() => void>(),
    ...overrides,
  };
}

describe('usePaletteCommands', () => {
  it('limits an empty query to four relevant actions and keeps diagnostics searchable', () => {
    const idle = usePaletteCommands(options());
    expect(idle).toHaveLength(4);
    expect(idle.map((command) => command.id)).toEqual(['open-image', 'open-folder', 'open-samples', 'theme']);
    const searched = usePaletteCommands(options({ query: 'journal' }));
    expect(searched.map((command) => command.id)).toEqual(['diagnostic-console']);
    expect(searched[0]?.group).toBe('Avancé');
  });

  it('offers 100 % in Photo with its shortcut and greys it out elsewhere', () => {
    const grid = usePaletteCommands(options({ query: '100 %', rootAvailable: true, selectedCount: 1 }));
    expect(grid.find((command) => command.id === 'focus-actual-size')?.disabled).toBe(true);
    const state = options({ query: '100 %', rootAvailable: true, selectedCount: 1, layoutMode: 'focus' });
    const photo = usePaletteCommands(state);
    const actual = photo.find((command) => command.id === 'focus-actual-size');
    expect(actual?.disabled).toBe(false);
    expect(actual?.meta).toMatch(/0|1/u);
    actual?.run();
    expect(state.onFocusActualSize).toHaveBeenCalledOnce();
    const fit = usePaletteCommands(options({ query: 'Ajuster', rootAvailable: true, layoutMode: 'focus' }));
    expect(fit.find((command) => command.id === 'reset-camera')?.label).toBe('Ajuster l’image à la fenêtre');
  });

  it('does not offer rotation or Focus without a selected image', () => {
    const searched = usePaletteCommands(options({ query: 'tourner', rootAvailable: true }));
    expect(searched.find((command) => command.id === 'rotate-clockwise')?.disabled).toBe(true);
    const focus = usePaletteCommands(options({ query: 'Photo', rootAvailable: true, selectedCount: 0 }));
    expect(focus.find((command) => command.id === 'focus')?.disabled).toBe(true);
    const ready = usePaletteCommands(options({ query: 'tourner', rootAvailable: true, selectedCount: 1 }));
    expect(ready.find((command) => command.id === 'rotate-clockwise')?.disabled).toBe(false);
  });

  it('offers Fill and image-only in Photo with the configured shortcuts', () => {
    const state = options({
      query: 'Remplir',
      layoutMode: 'focus',
      rootAvailable: true,
      selectedCount: 1,
      shortcutBindings: { ...DEFAULT_SHORTCUT_BINDINGS, fill: 'shift+m' },
    });
    const fill = usePaletteCommands(state).find((command) => command.id === 'focus-fill');
    expect(fill?.disabled).toBe(false);
    expect(fill?.meta).toMatch(/^(?:Shift\+|⇧)M$/u);
    fill?.run();
    expect(state.onFocusFill).toHaveBeenCalledOnce();
    expect(usePaletteCommands(options({ query: 'Remplir' }))[0]?.disabled).toBe(true);
    const zenState = options({ query: 'Restaurer', layoutMode: 'focus', photoZen: true });
    const zen = usePaletteCommands(zenState).find((command) => command.id === 'photo-zen');
    expect(zen?.meta).toBe('H');
    zen?.run();
    expect(zenState.onTogglePhotoZen).toHaveBeenCalledOnce();
    const rename = usePaletteCommands(options({ query: 'Renommer', rootAvailable: true, selectedCount: 1 }));
    expect(rename[0]?.meta).toBe('F2');
  });

  it('offers Finder reveal and fullscreen once a file is selected', () => {
    const empty = usePaletteCommands(options({ query: 'Révéler', rootAvailable: true }));
    expect(empty.find((command) => command.id === 'reveal-in-file-manager')?.disabled).toBe(true);
    const state = options({ query: 'Révéler', rootAvailable: true, selectedCount: 1 });
    const ready = usePaletteCommands(state);
    const reveal = ready.find((command) => command.id === 'reveal-in-file-manager');
    expect(reveal?.disabled).toBe(false);
    reveal?.run();
    expect(state.onRevealInFileManager).toHaveBeenCalledOnce();
    const fullscreen = usePaletteCommands(options({ query: 'Plein écran', nativeFullscreen: true }));
    expect(fullscreen.find((command) => command.id === 'toggle-fullscreen')?.label).toBe(
      'Quitter le plein écran',
    );
    const trash = usePaletteCommands(options({ query: 'corbeille', rootAvailable: true, selectedCount: 1 }));
    expect(trash.find((command) => command.id === 'move-to-trash')?.disabled).toBe(false);
  });

  it('offers Open and Open with once a file is selected', () => {
    const empty = usePaletteCommands(options({ query: 'Ouvrir', rootAvailable: true }));
    expect(empty.find((command) => command.id === 'open-default')?.disabled).toBe(true);
    expect(empty.find((command) => command.id === 'open-with')?.disabled).toBe(true);
    const state = options({ query: 'Ouvrir', rootAvailable: true, selectedCount: 1 });
    const ready = usePaletteCommands(state);
    const openDefault = ready.find((command) => command.id === 'open-default');
    const openWith = ready.find((command) => command.id === 'open-with');
    expect(openDefault?.disabled).toBe(false);
    expect(openWith?.disabled).toBe(false);
    expect(openWith?.label).toBe('Ouvrir avec…');
    openDefault?.run();
    openWith?.run();
    expect(state.onOpenDefault).toHaveBeenCalledOnce();
    expect(state.onOpenWith).toHaveBeenCalledOnce();
  });

  it('offers shortcut help from the palette', () => {
    const state = options({ query: 'Aide' });
    const ready = usePaletteCommands(state);
    const help = ready.find((command) => command.id === 'shortcut-help');
    expect(help?.disabled).toBeFalsy();
    expect(help?.meta).toBe('?');
    help?.run();
    expect(state.onToggleShortcutHelp).toHaveBeenCalledOnce();
  });

  it('toggles the Photo filmstrip from the palette', () => {
    const visible = usePaletteCommands(options({ query: 'voisines' }));
    expect(visible.find((command) => command.id === 'photo-filmstrip')?.label).toBe(
      'Masquer les images voisines',
    );
    const hidden = options({ query: 'voisines', photoFilmstripVisible: false });
    const command = usePaletteCommands(hidden).find((entry) => entry.id === 'photo-filmstrip');
    expect(command?.label).toBe('Afficher les images voisines');
    command?.run();
    expect(hidden.onTogglePhotoFilmstrip).toHaveBeenCalledOnce();
  });

  it('cycles the Photo background from the palette', () => {
    const theme = usePaletteCommands(options({ query: 'fond' }));
    expect(theme.find((command) => command.id === 'photo-background')?.label).toBe('Fond Photo : Thème');
    const black = options({ query: 'fond', photoBackground: 'black' });
    const command = usePaletteCommands(black).find((entry) => entry.id === 'photo-background');
    expect(command?.label).toBe('Fond Photo : Noir');
    command?.run();
    expect(black.onCyclePhotoBackground).toHaveBeenCalledOnce();
  });
});
