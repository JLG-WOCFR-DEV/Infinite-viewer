import { afterEach, describe, expect, it, vi } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { beginExclusiveCommand, resetExclusiveCommandForTests } from '../native-menu-model';
import {
  dispatchNativeMenuAction,
  useNativeApplicationMenu,
  type NativeMenuHandlers,
} from './use-native-application-menu';

vi.mock('react', () => ({
  useEffect: (setup: () => void | (() => void)) => setup(),
  useEffectEvent: (callback: unknown) => callback,
}));

function handlers(overrides: Partial<NativeMenuHandlers> = {}): NativeMenuHandlers {
  return {
    onOpenImage: vi.fn<NativeMenuHandlers['onOpenImage']>(),
    onOpenFolder: vi.fn<NativeMenuHandlers['onOpenFolder']>(),
    onFind: vi.fn<NativeMenuHandlers['onFind']>(),
    onSetPreferencesOpen: vi.fn<NativeMenuHandlers['onSetPreferencesOpen']>(),
    preferencesOpen: false,
    onToggleDiagnosticConsole: vi.fn<NativeMenuHandlers['onToggleDiagnosticConsole']>(),
    onRevealInFileManager: vi.fn<NativeMenuHandlers['onRevealInFileManager']>(),
    onCopySelectionPath: vi.fn<NativeMenuHandlers['onCopySelectionPath']>(),
    onMoveToTrash: vi.fn<NativeMenuHandlers['onMoveToTrash']>(),
    onUndoTrash: vi.fn<NativeMenuHandlers['onUndoTrash']>(),
    onResetCamera: vi.fn<NativeMenuHandlers['onResetCamera']>(),
    onSetFocusInspect: vi.fn<NativeMenuHandlers['onSetFocusInspect']>(),
    onToggleInspector: vi.fn<NativeMenuHandlers['onToggleInspector']>(),
    onToggleShortcutHelp: vi.fn<NativeMenuHandlers['onToggleShortcutHelp']>(),
    onEnterFocus: vi.fn<NativeMenuHandlers['onEnterFocus']>(),
    onNavigateFocus: vi.fn<NativeMenuHandlers['onNavigateFocus']>(),
    onClassificationChange: vi.fn<NativeMenuHandlers['onClassificationChange']>(),
    onRotate: vi.fn<NativeMenuHandlers['onRotate']>(),
    onZoom: vi.fn<NativeMenuHandlers['onZoom']>(),
    onToggleSlideshow: vi.fn<NativeMenuHandlers['onToggleSlideshow']>(),
    ...overrides,
  };
}

describe('native application menu hook', () => {
  afterEach(() => {
    resetExclusiveCommandForTests();
    vi.unstubAllGlobals();
  });

  it('does not subscribe twice outside Tauri', () => {
    vi.stubGlobal('window', { __TAURI_INTERNALS__: undefined });
    const state = handlers();
    useNativeApplicationMenu(
      {
        rootAvailable: false,
        selectedCount: 0,
        layoutMode: 'grid',
        modalOpen: false,
        commandPaletteOpen: false,
        shortcutHelpOpen: false,
      },
      {
        ...DEFAULT_SHORTCUT_BINDINGS,
        enterFocus: 'enter',
        previousImage: 'arrowleft',
        nextImage: 'arrowright',
        toggleFavorite: 'f',
        rotateClockwise: 'r',
        rotateCounterclockwise: 'shift+r',
        zoomIn: '+',
        zoomOut: '-',
      },
      state,
    );
    expect(state.onOpenImage).not.toHaveBeenCalled();
  });

  it('dispatches a menu action once when the keyboard repeats it', () => {
    const state = handlers();
    dispatchNativeMenuAction('openImage', state);
    dispatchNativeMenuAction('openImage', state);
    expect(state.onOpenImage).toHaveBeenCalledOnce();
    dispatchNativeMenuAction('fit', state);
    expect(state.onResetCamera).toHaveBeenCalledOnce();
    dispatchNativeMenuAction('fill', state);
    expect(state.onSetFocusInspect).toHaveBeenCalledWith('fill');
  });

  it('ignores a keyboard burst after the same native menu action', () => {
    expect(beginExclusiveCommand('openImage', 1)).toBe(true);
    expect(beginExclusiveCommand('openImage', 20)).toBe(false);
  });
});
