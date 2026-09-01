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
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'zoomIn', 'f')).toBe('toggleFavorite');
    expect(shortcutConflict(DEFAULT_SHORTCUT_BINDINGS, 'toggleFavorite', 'f')).toBeNull();
  });
});
