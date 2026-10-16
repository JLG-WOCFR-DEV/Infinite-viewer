import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  DEFAULT_SHORTCUT_BINDINGS,
  fixedShortcutDisplayLabel,
  normalizeStoredShortcut,
  shortcutConflict,
  shortcutDisplayLabel,
  shortcutFromKeyboardEvent,
  shortcutMatches,
  shortcutToMenuAccelerator,
} from './shortcut-bindings';
import { EDITABLE_SHORTCUT_ACTIONS, ZEIGER_SHORTCUT_BINDINGS } from './shortcut-registry';

type ShortcutKeyboardEvent = Parameters<typeof shortcutFromKeyboardEvent>[0];

function keyboardEvent(overrides: Partial<ShortcutKeyboardEvent> = {}): ShortcutKeyboardEvent {
  return {
    altKey: false,
    code: 'KeyF',
    ctrlKey: false,
    key: 'f',
    metaKey: false,
    shiftKey: false,
    ...overrides,
  };
}

describe('custom shortcut bindings', () => {
  beforeEach(() => vi.stubGlobal('navigator', { platform: 'MacIntel' }));
  afterEach(() => vi.unstubAllGlobals());

  it('keeps both complete profiles free of conflicts on Mac and Windows', () => {
    for (const bindings of [DEFAULT_SHORTCUT_BINDINGS, ZEIGER_SHORTCUT_BINDINGS]) {
      for (const mac of [true, false]) {
        for (const action of EDITABLE_SHORTCUT_ACTIONS) {
          expect(shortcutConflict(bindings, action, bindings[action], mac)).toBeNull();
        }
      }
    }
  });

  it.each([
    ['SHIFT+PRIMARY+R', 'primary+shift+r'],
    ['primary+shift++', 'primary++'],
    ['shift+?', '?'],
    ['F11', 'f11'],
    [' ', ' '],
    ['primary+primary+r', null],
    ['ctrl+r', null],
    ['Dead', null],
    ['', null],
  ])('normalizes legacy storage %s without inventing a binding', (stored, normalized) => {
    expect(normalizeStoredShortcut(stored ?? '')).toBe(normalized);
  });

  it('uses the semantic AZERTY letter and punctuation instead of their QWERTY positions', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: 'z', code: 'KeyW' }))).toBe('z');
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: ',', code: 'KeyM', metaKey: true }))).toBe(
      'primary+,',
    );
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: ')', code: 'Minus' }))).toBe(')');
  });

  it('retains the explicit physical number-row convention and supports numpad zoom', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: 'é', code: 'Digit2' }))).toBe('2');
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: '+', code: 'NumpadAdd' }))).toBe('+');
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: '-', code: 'NumpadSubtract' }))).toBe('-');
  });

  it('keeps Control distinct from Command on Mac, and Meta distinct from Control on Windows', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ ctrlKey: true }))).toBe('control+f');
    expect(shortcutFromKeyboardEvent(keyboardEvent({ metaKey: true, ctrlKey: true }))).toBe(
      'primary+control+f',
    );
    vi.stubGlobal('navigator', { platform: 'Win32' });
    expect(shortcutFromKeyboardEvent(keyboardEvent({ ctrlKey: true }))).toBe('primary+f');
    expect(shortcutFromKeyboardEvent(keyboardEvent({ metaKey: true }))).toBe('meta+f');
  });

  it('does not capture a dead key or AltGraph as an application shortcut', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: 'Dead', code: 'KeyE', altKey: true }))).toBeNull();
    expect(
      shortcutFromKeyboardEvent({
        ...keyboardEvent({ key: '€', code: 'KeyE', ctrlKey: true, altKey: true }),
        getModifierState: (name: string) => name === 'AltGraph',
      }),
    ).toBeNull();
  });

  it('normalizes shifted punctuation consistently with its reservation', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ key: '?', code: 'Slash', shiftKey: true }))).toBe('?');
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'f11')).toEqual({
      kind: 'reserved',
      label: 'Plein écran',
    });
  });

  it('rejects Mac system commands and Canvas conflicts for viewport-wide actions', () => {
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'primary+q')).toEqual({
      kind: 'reserved',
      label: 'Quitter l’application',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'primary+m')).toEqual({
      kind: 'reserved',
      label: 'Réduire la fenêtre',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'primary+w')).toEqual({
      kind: 'reserved',
      label: 'Fermer la fenêtre',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'primary+shift+z')).toEqual({
      kind: 'reserved',
      label: 'Rétablir le canvas',
    });
  });

  it('normalizes cross-platform primary modifiers and printable keys', () => {
    expect(shortcutFromKeyboardEvent(keyboardEvent({ code: 'Comma', key: ',', metaKey: true }))).toBe(
      'primary+,',
    );
    expect(shortcutFromKeyboardEvent(keyboardEvent({ code: 'KeyR', key: 'R', shiftKey: true }))).toBe(
      'shift+r',
    );
    expect(shortcutFromKeyboardEvent(keyboardEvent({ code: 'Equal', key: '+', shiftKey: true }))).toBe('+');
  });

  it('matches normalized events and formats platform labels', () => {
    expect(shortcutMatches(keyboardEvent(), DEFAULT_SHORTCUT_BINDINGS.toggleFavorite)).toBe(true);
    expect(shortcutDisplayLabel('primary+,', true)).toBe('⌘,');
    expect(shortcutDisplayLabel('shift+r', false)).toBe('Maj+R');
    expect(shortcutDisplayLabel('+', true)).toBe('+');
    expect(shortcutDisplayLabel('primary++', true)).toBe('⌘+');
    expect(shortcutDisplayLabel('primary++', false)).toBe('Ctrl++');
  });

  it('converts stored bindings to native menu accelerators', () => {
    expect(shortcutToMenuAccelerator('primary+o')).toBe('CmdOrCtrl+O');
    expect(shortcutToMenuAccelerator('primary+shift+o')).toBe('CmdOrCtrl+Shift+O');
    expect(shortcutToMenuAccelerator('primary+,')).toBe('CmdOrCtrl+,');
    expect(shortcutToMenuAccelerator('primary++')).toBe('CmdOrCtrl+Plus');
    expect(shortcutToMenuAccelerator('f11')).toBe('F11');
  });

  it('formats fixed registry shortcuts from the same binding the dispatcher uses', () => {
    expect(fixedShortcutDisplayLabel('diagnostics', true)).toBe('⌥⌘J');
    expect(fixedShortcutDisplayLabel('diagnostics', false)).toBe('Ctrl+Alt+J');
    expect(fixedShortcutDisplayLabel('preferences', true)).toBe('⌘,');
    expect(fixedShortcutDisplayLabel('preferences', false)).toBe('Ctrl+,');
  });

  it('rejects a binding already assigned to another action', () => {
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'f')).toEqual({
      kind: 'binding',
      action: 'toggleFavorite',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'toggleFavorite', 'f')).toBeNull();
  });

  it('rejects reserved shortcuts in every context where an editable command executes', () => {
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'enterFocus', 'c')).toEqual({
      kind: 'binding',
      action: 'compare',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'toggleFavorite', ' ')).toEqual({
      kind: 'reserved',
      label: 'Aperçu Photo',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', '5')).toEqual({
      kind: 'reserved',
      label: 'Classement',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'enterFocus', 'primary+a')).toEqual({
      kind: 'reserved',
      label: 'Sélectionner tout',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'rotateClockwise', 'primary+z')).toEqual({
      kind: 'reserved',
      label: 'Annuler la corbeille',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'rotateClockwise', 'primary+shift+z')).toEqual({
      kind: 'reserved',
      label: 'Rétablir le canvas',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'primary+k')).toEqual({
      kind: 'reserved',
      label: 'Palette de commandes',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', '?')).toEqual({
      kind: 'reserved',
      label: 'Aide des raccourcis',
    });
  });
});
