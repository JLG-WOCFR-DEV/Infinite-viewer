import { describe, expect, it } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { isShortcutHelpEvent, shortcutHelpGroups } from './shortcut-help-model';

describe('shortcut help catalog', () => {
  it('opens on ? without modifiers and ignores command chords', () => {
    expect(isShortcutHelpEvent({ key: '?', altKey: false, ctrlKey: false, metaKey: false })).toBe(true);
    expect(isShortcutHelpEvent({ key: '/', altKey: false, ctrlKey: false, metaKey: false })).toBe(false);
    expect(isShortcutHelpEvent({ key: '?', altKey: false, ctrlKey: false, metaKey: true })).toBe(false);
  });

  it('lists current bindings without inventing a filesystem path', () => {
    const groups = shortcutHelpGroups({ ...DEFAULT_SHORTCUT_BINDINGS, enterFocus: 'v', zoomIn: ']' }, true);
    expect(groups.map((group) => group.id)).toEqual(['navigation', 'display', 'file', 'interface']);
    expect(groups.flatMap((group) => group.rows).find((row) => row.id === 'photo')).toEqual({
      id: 'photo',
      label: 'Ouvrir en Photo',
      keys: 'V',
    });
    expect(groups.flatMap((group) => group.rows).find((row) => row.id === 'zoom-in')?.keys).toBe(']');
    expect(groups.flatMap((group) => group.rows).find((row) => row.id === 'help')?.keys).toBe('?');
    expect(JSON.stringify(groups)).not.toMatch(/\/Users\/|C:\\\\|file:\/\//u);
  });
});
