import { describe, expect, it } from 'vitest';

import {
  DEFAULT_SHORTCUT_BINDINGS,
  shortcutConflict,
  shortcutDisplayLabel,
  shortcutFromKeyboardEvent,
  shortcutMatches,
} from './shortcut-bindings';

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

  it('rejects a binding already assigned to another action', () => {
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'f')).toEqual({
      kind: 'binding',
      action: 'toggleFavorite',
    });
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'toggleFavorite', 'f')).toBeNull();
  });

  it('rejects reserved shortcuts in overlapping scopes and allows canvas undo beside Photo rotation', () => {
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'enterFocus', 'c')).toEqual({
      kind: 'reserved',
      label: 'Comparer',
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
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'rotateClockwise', 'primary+shift+z')).toBeNull();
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
