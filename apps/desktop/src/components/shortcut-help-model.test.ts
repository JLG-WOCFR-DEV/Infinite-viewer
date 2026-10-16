import { describe, expect, it } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { isShortcutHelpEvent, shortcutHelpGroups } from './shortcut-help-model';

describe('shortcut help catalog', () => {
  it('shows relevant commands for Photo and Grid without Canvas history', () => {
    const photo = shortcutHelpGroups(DEFAULT_SHORTCUT_BINDINGS, true, 'focus').flatMap((group) => group.rows);
    const grid = shortcutHelpGroups(DEFAULT_SHORTCUT_BINDINGS, true, 'grid').flatMap((group) => group.rows);
    expect(photo.some((row) => row.id === 'fill')).toBe(true);
    expect(photo.find((row) => row.id === 'playback')?.keys).toBe('Espace');
    expect(photo.some((row) => row.id === 'preview')).toBe(false);
    expect(grid.some((row) => row.id === 'playback')).toBe(false);
    expect(grid.find((row) => row.id === 'preview')?.keys).toBe('Espace');
    expect(photo.some((row) => row.id === 'undo-canvas')).toBe(false);
    expect(grid.some((row) => row.id === 'fill')).toBe(false);
    expect(grid.some((row) => row.id === 'photo')).toBe(true);
  });
  it('includes every editable command, including favorites and both rotations', () => {
    const rows = shortcutHelpGroups(
      { ...DEFAULT_SHORTCUT_BINDINGS, toggleFavorite: 'v', rotateCounterclockwise: 'alt+r' },
      true,
    ).flatMap((group) => group.rows);
    expect(rows.find((row) => row.id === 'favorite')?.keys).toBe('V');
    expect(rows.find((row) => row.id === 'rotate-clockwise')?.keys).toBe('R');
    expect(rows.find((row) => row.id === 'rotate-counterclockwise')?.keys).toBe('⌥R');
  });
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
    expect(groups.flatMap((group) => group.rows).find((row) => row.id === 'zoom-in')?.keys).toBe('] / ⌘+');
    expect(groups.flatMap((group) => group.rows).find((row) => row.id === 'help')?.keys).toBe('?');
    expect(JSON.stringify(groups)).not.toMatch(/\/Users\/|C:\\\\|file:\/\//u);
  });

  it('announces the executed diagnostic and preferences keys on each platform', () => {
    const customized = { ...DEFAULT_SHORTCUT_BINDINGS, toggleFavorite: 'j' };
    const macRows = shortcutHelpGroups(customized, true).flatMap((group) => group.rows);
    const windowsRows = shortcutHelpGroups(customized, false).flatMap((group) => group.rows);
    expect(macRows.find((row) => row.id === 'diagnostics')).toEqual({
      id: 'diagnostics',
      label: 'Journal de diagnostic',
      keys: '⌥⌘J',
    });
    expect(windowsRows.find((row) => row.id === 'diagnostics')?.keys).toBe('Ctrl+Alt+J');
    expect(macRows.find((row) => row.id === 'preferences')?.keys).toBe('⌘,');
    expect(windowsRows.find((row) => row.id === 'preferences')?.keys).toBe('Ctrl+,');
  });
});
