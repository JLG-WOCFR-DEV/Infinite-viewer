import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { useApplicationShortcuts } from './use-application-shortcuts';

// Run the real listener without a renderer; browser E2E covers React bubbling through the listbox.
vi.mock('react', () => ({
  useEffect: (setup: () => void) => setup(),
  useEffectEvent: (callback: unknown) => callback,
}));

class ShortcutElement extends EventTarget {
  tagName = 'DIV';
  parentElement: ShortcutElement | null = null;
  isContentEditable = false;
  inViewport = false;

  getAttribute(): null {
    return null;
  }

  closest(): ShortcutElement | null {
    return this.inViewport ? this : null;
  }
}

type Options = Parameters<typeof useApplicationShortcuts>[0];
type KeyOverrides = Partial<
  Pick<
    KeyboardEvent,
    'key' | 'code' | 'altKey' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'repeat' | 'isComposing'
  >
>;

function options(overrides: Partial<Options> = {}): Options {
  return {
    commandPaletteOpen: false,
    preferencesOpen: false,
    cropDraftActive: false,
    layoutMode: 'focus',
    focusSession: 'persistent',
    focusInspect: 'fit',
    renameActive: false,
    selectedLocationKey: 'photo-1',
    selectedAssetCount: 1,
    shortcutBindings: DEFAULT_SHORTCUT_BINDINGS,
    onSetCommandPaletteOpen: vi.fn<Options['onSetCommandPaletteOpen']>(),
    onSetPreferencesOpen: vi.fn<Options['onSetPreferencesOpen']>(),
    onToggleDiagnosticConsole: vi.fn<Options['onToggleDiagnosticConsole']>(),
    onDiscardCrop: vi.fn<Options['onDiscardCrop']>(),
    onEnterCompare: vi.fn<Options['onEnterCompare']>(),
    onExitCompare: vi.fn<Options['onExitCompare']>(),
    onEnterFocus: vi.fn<Options['onEnterFocus']>(),
    onEnterPreview: vi.fn<Options['onEnterPreview']>(),
    onExitFocus: vi.fn<Options['onExitFocus']>(),
    onSetFocusInspect: vi.fn<Options['onSetFocusInspect']>(),
    onApplyCrop: vi.fn<Options['onApplyCrop']>(),
    onRotate: vi.fn<Options['onRotate']>(),
    onClassificationChange: vi.fn<Options['onClassificationChange']>(),
    onSelectAll: vi.fn<Options['onSelectAll']>(),
    onNavigateFocus: vi.fn<Options['onNavigateFocus']>(),
    onNavigateFocusBoundary: vi.fn<Options['onNavigateFocusBoundary']>(),
    onMoveSelection: vi.fn<Options['onMoveSelection']>(),
    onMoveSelectionToBoundary: vi.fn<Options['onMoveSelectionToBoundary']>(),
    onNavigateGrid: vi.fn<Options['onNavigateGrid']>(),
    onRevealSelection: vi.fn<Options['onRevealSelection']>(),
    onZoom: vi.fn<Options['onZoom']>(),
    onResetCamera: vi.fn<Options['onResetCamera']>(),
    onUndoCanvas: vi.fn<Options['onUndoCanvas']>(),
    onRedoCanvas: vi.fn<Options['onRedoCanvas']>(),
    onToggleNativeFullscreen: vi.fn<Options['onToggleNativeFullscreen']>(),
    onRevealInFileManager: vi.fn<Options['onRevealInFileManager']>(),
    onCopySelectionPath: vi.fn<Options['onCopySelectionPath']>(),
    onMoveToTrash: vi.fn<Options['onMoveToTrash']>(),
    onUndoTrash: vi.fn<Options['onUndoTrash']>(),
    onToggleInspector: vi.fn<Options['onToggleInspector']>(),
    slideshowPlaying: false,
    onToggleSlideshow: vi.fn<Options['onToggleSlideshow']>(),
    shortcutHelpOpen: false,
    onToggleShortcutHelp: vi.fn<Options['onToggleShortcutHelp']>(),
    ...overrides,
  };
}

let viewport: ShortcutElement;
let documentState: { activeElement: ShortcutElement; querySelector: () => ShortcutElement | null };

function keyEvent(overrides: KeyOverrides = {}, target = viewport, path: EventTarget[] = [target]): Event {
  const event = new Event('keydown', { cancelable: true });
  Object.assign(event, {
    key: 'Enter',
    code: 'Enter',
    altKey: false,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    repeat: false,
    isComposing: false,
    composedPath: () => path,
    ...overrides,
  });
  Object.defineProperty(event, 'target', { value: target });
  return event;
}

beforeEach(() => {
  viewport = new ShortcutElement();
  viewport.inViewport = true;
  documentState = { activeElement: viewport, querySelector: () => null };
  vi.stubGlobal('Element', ShortcutElement);
  vi.stubGlobal('HTMLElement', ShortcutElement);
  vi.stubGlobal('document', documentState);
  vi.stubGlobal('window', new EventTarget());
});

afterEach(() => vi.unstubAllGlobals());

describe('application shortcut ownership', () => {
  it('applies a crop once instead of entering Focus', () => {
    const state = options({ cropDraftActive: true });
    useApplicationShortcuts(state);
    const event = keyEvent();
    window.dispatchEvent(event);
    expect(state.onApplyCrop).toHaveBeenCalledOnce();
    expect(state.onEnterFocus).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(true);
  });

  it('does not submit a crop again on key repeat', () => {
    const state = options({ cropDraftActive: true });
    useApplicationShortcuts(state);
    window.dispatchEvent(keyEvent({ repeat: true }));
    expect(state.onApplyCrop).not.toHaveBeenCalled();
    expect(state.onEnterFocus).not.toHaveBeenCalled();
  });

  it.each(['Enter', 'Escape'])('leaves %s to the open command palette', (key) => {
    const state = options({ commandPaletteOpen: true, cropDraftActive: true });
    useApplicationShortcuts(state);
    const event = keyEvent({ key, code: key });
    window.dispatchEvent(event);
    expect(state.onApplyCrop).not.toHaveBeenCalled();
    expect(state.onDiscardCrop).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it.each(['preferencesOpen', 'renameActive'] as const)('leaves Enter to %s', (owner) => {
    const state = options({ [owner]: true, cropDraftActive: true });
    useApplicationShortcuts(state);
    const event = keyEvent();
    window.dispatchEvent(event);
    expect(state.onApplyCrop).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it.each(['input', 'editable-ancestor', 'active-element', 'composed-path'] as const)(
    'leaves crop Escape to an editing context: %s',
    (context) => {
      const editor = new ShortcutElement();
      editor.tagName = 'INPUT';
      const child = new ShortcutElement();
      child.inViewport = true;
      let target = viewport;
      let path: EventTarget[] = [viewport];
      if (context === 'input') target = editor;
      if (context === 'editable-ancestor') {
        editor.tagName = 'DIV';
        editor.isContentEditable = true;
        child.parentElement = editor;
        target = child;
      }
      if (context === 'active-element') documentState.activeElement = editor;
      if (context === 'composed-path') path = [editor, viewport];
      const state = options({ cropDraftActive: true });
      useApplicationShortcuts(state);
      const event = keyEvent({ key: 'Escape', code: 'Escape' }, target, path);
      window.dispatchEvent(event);
      expect(state.onDiscardCrop).not.toHaveBeenCalled();
      expect(event.defaultPrevented).toBe(false);
    },
  );

  it.each(['prevented', 'composing', 'menu'] as const)('does not act during %s input', (context) => {
    const state = options({ cropDraftActive: true });
    useApplicationShortcuts(state);
    const event = keyEvent({ isComposing: context === 'composing' });
    if (context === 'prevented') event.preventDefault();
    if (context === 'menu') documentState.querySelector = () => new ShortcutElement();
    window.dispatchEvent(event);
    expect(state.onApplyCrop).not.toHaveBeenCalled();
  });

  it.each(['ctrlKey', 'metaKey'] as const)('executes a configured rotation with %s', (modifier) => {
    const state = options({
      shortcutBindings: { ...DEFAULT_SHORTCUT_BINDINGS, rotateClockwise: 'primary+r' },
    });
    useApplicationShortcuts(state);
    const event = keyEvent({ key: 'r', code: 'KeyR', [modifier]: true });
    window.dispatchEvent(event);
    expect(state.onRotate).toHaveBeenCalledExactlyOnceWith('clockwise');
    expect(event.defaultPrevented).toBe(true);
  });

  it.each(['focus', 'compare'] as const)('uses modified previous/next bindings in %s', (layoutMode) => {
    const state = options({
      layoutMode,
      shortcutBindings: {
        ...DEFAULT_SHORTCUT_BINDINGS,
        previousImage: 'primary+h',
        nextImage: 'alt+l',
      },
    });
    useApplicationShortcuts(state);
    window.dispatchEvent(keyEvent({ key: 'h', code: 'KeyH', ctrlKey: true }));
    window.dispatchEvent(keyEvent({ key: 'l', code: 'KeyL', altKey: true }));
    expect(state.onNavigateFocus).toHaveBeenCalledTimes(2);
    expect(state.onNavigateFocus).toHaveBeenNthCalledWith(1, -1);
    expect(state.onNavigateFocus).toHaveBeenNthCalledWith(2, 1);
  });

  it('exits Focus with Escape from a chrome button after opening Photo from Compare', () => {
    const button = new ShortcutElement();
    button.tagName = 'BUTTON';
    const state = options({ layoutMode: 'focus' });
    useApplicationShortcuts(state);
    const event = keyEvent({ key: 'Escape', code: 'Escape' }, button, [button]);
    window.dispatchEvent(event);
    expect(state.onExitFocus).toHaveBeenCalledOnce();
    expect(event.defaultPrevented).toBe(true);
  });

  it.each(['ctrlKey', 'metaKey'] as const)('resets the camera with primary+0 and never rates', (modifier) => {
    const state = options({ layoutMode: 'grid' });
    useApplicationShortcuts(state);
    const event = keyEvent({ key: '0', code: 'Digit0', [modifier]: true });
    window.dispatchEvent(event);
    expect(state.onResetCamera).toHaveBeenCalledOnce();
    expect(state.onClassificationChange).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(true);
  });

  it('keeps bare digits as ratings in Photo', () => {
    const state = options();
    useApplicationShortcuts(state);
    window.dispatchEvent(keyEvent({ key: '1', code: 'Digit1' }));
    expect(state.onClassificationChange).toHaveBeenCalledExactlyOnceWith({ rating: 1 });
    expect(state.onSetFocusInspect).not.toHaveBeenCalled();
  });

  it('switches Photo to 100 % with primary+1 and toggles with Z', () => {
    const state = options({ focusInspect: 'fit' });
    useApplicationShortcuts(state);
    window.dispatchEvent(keyEvent({ key: '1', code: 'Digit1', metaKey: true }));
    expect(state.onSetFocusInspect).toHaveBeenNthCalledWith(1, 'actual');
    window.dispatchEvent(keyEvent({ key: 'z', code: 'KeyZ' }));
    expect(state.onSetFocusInspect).toHaveBeenNthCalledWith(2, 'actual');
    window.dispatchEvent(keyEvent({ key: 'z', code: 'KeyZ', repeat: true }));
    expect(state.onSetFocusInspect).toHaveBeenCalledTimes(2);
  });

  it('toggles Photo with Z from a chrome button, not only the listbox', () => {
    const button = new ShortcutElement();
    button.tagName = 'BUTTON';
    const state = options({ focusInspect: 'fit' });
    useApplicationShortcuts(state);
    const event = keyEvent({ key: 'z', code: 'KeyZ' }, button, [button]);
    window.dispatchEvent(event);
    expect(state.onSetFocusInspect).toHaveBeenCalledExactlyOnceWith('actual');
    expect(event.defaultPrevented).toBe(true);
  });

  it('does not steal Z from an editable field in Photo', () => {
    const input = new ShortcutElement();
    input.tagName = 'INPUT';
    const state = options({ focusInspect: 'fit' });
    useApplicationShortcuts(state);
    const event = keyEvent({ key: 'z', code: 'KeyZ' }, input, [input]);
    window.dispatchEvent(event);
    expect(state.onSetFocusInspect).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it('toggles back to Ajuster with Z from 100 % and ignores Z outside Photo', () => {
    const actual = options({ focusInspect: 'actual' });
    useApplicationShortcuts(actual);
    window.dispatchEvent(keyEvent({ key: 'z', code: 'KeyZ' }));
    expect(actual.onSetFocusInspect).toHaveBeenCalledExactlyOnceWith('fit');
    vi.stubGlobal('window', new EventTarget());
    const grid = options({ layoutMode: 'grid' });
    useApplicationShortcuts(grid);
    window.dispatchEvent(keyEvent({ key: 'z', code: 'KeyZ' }));
    window.dispatchEvent(keyEvent({ key: '1', code: 'Digit1', metaKey: true }));
    expect(grid.onSetFocusInspect).not.toHaveBeenCalled();
  });

  it('toggles native fullscreen with F11 from chrome and reveals the file with ⌥⌘R', () => {
    const button = new ShortcutElement();
    button.tagName = 'BUTTON';
    const state = options();
    useApplicationShortcuts(state);
    const fullscreen = keyEvent({ key: 'F11', code: 'F11' }, button, [button]);
    window.dispatchEvent(fullscreen);
    expect(state.onToggleNativeFullscreen).toHaveBeenCalledOnce();
    expect(fullscreen.defaultPrevented).toBe(true);
    const reveal = keyEvent({ key: 'r', code: 'KeyR', metaKey: true, altKey: true }, button, [button]);
    window.dispatchEvent(reveal);
    expect(state.onRevealInFileManager).toHaveBeenCalledOnce();
    const copy = keyEvent({ key: 'c', code: 'KeyC', metaKey: true, altKey: true });
    window.dispatchEvent(copy);
    expect(state.onCopySelectionPath).toHaveBeenCalledOnce();
    const trash = keyEvent({ key: 'Backspace', code: 'Backspace', metaKey: true });
    window.dispatchEvent(trash);
    expect(state.onMoveToTrash).toHaveBeenCalledOnce();
    const undo = keyEvent({ key: 'z', code: 'KeyZ', metaKey: true });
    window.dispatchEvent(undo);
    expect(state.onUndoTrash).toHaveBeenCalledOnce();
    const info = keyEvent({ key: 'i', code: 'KeyI' }, button, [button]);
    window.dispatchEvent(info);
    expect(state.onToggleInspector).toHaveBeenCalledOnce();
    const slideshow = keyEvent({ key: 's', code: 'KeyS' }, button, [button]);
    window.dispatchEvent(slideshow);
    expect(state.onToggleSlideshow).toHaveBeenCalledOnce();
  });

  it('toggles shortcut help with ?', () => {
    const state = options({ shortcutHelpOpen: false });
    useApplicationShortcuts(state);
    const help = keyEvent({ key: '?', code: 'Slash', shiftKey: true });
    window.dispatchEvent(help);
    expect(state.onToggleShortcutHelp).toHaveBeenCalledOnce();
    expect(help.defaultPrevented).toBe(true);
  });

  it('closes shortcut help with Escape before stopping the slideshow', () => {
    const state = options({ shortcutHelpOpen: true, slideshowPlaying: true });
    useApplicationShortcuts(state);
    const escape = keyEvent({ key: 'Escape', code: 'Escape' });
    window.dispatchEvent(escape);
    expect(state.onToggleShortcutHelp).toHaveBeenCalledOnce();
    expect(state.onToggleSlideshow).not.toHaveBeenCalled();
    expect(state.onExitFocus).not.toHaveBeenCalled();
  });

  it('stops the slideshow with Escape before leaving Photo', () => {
    const state = options({ slideshowPlaying: true });
    useApplicationShortcuts(state);
    const escape = keyEvent({ key: 'Escape', code: 'Escape' });
    window.dispatchEvent(escape);
    expect(state.onToggleSlideshow).toHaveBeenCalledOnce();
    expect(state.onExitFocus).not.toHaveBeenCalled();
    expect(escape.defaultPrevented).toBe(true);
  });

  it('uses the configured Focus key and releases the old Enter binding', () => {
    const state = options({
      layoutMode: 'grid',
      shortcutBindings: { ...DEFAULT_SHORTCUT_BINDINGS, enterFocus: 'v' },
    });
    useApplicationShortcuts(state);
    window.dispatchEvent(keyEvent());
    expect(state.onEnterFocus).not.toHaveBeenCalled();
    window.dispatchEvent(keyEvent({ key: 'v', code: 'KeyV' }));
    expect(state.onEnterFocus).toHaveBeenCalledOnce();
  });
});
