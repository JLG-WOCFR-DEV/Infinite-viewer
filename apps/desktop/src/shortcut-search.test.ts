import { describe, expect, it } from 'vitest';
import { DEFAULT_SHORTCUT_BINDINGS } from './shortcut-registry';
import { searchShortcutActions, shortcutAvailableInLayout } from './shortcut-search';

describe('shortcut discovery', () => {
  it('finds accented action names, descriptions and customized keys', () => {
    expect(searchShortcutActions(' premiere   image ', DEFAULT_SHORTCUT_BINDINGS, true)).toEqual([
      'firstImage',
    ]);
    expect(searchShortcutActions('non destructive', DEFAULT_SHORTCUT_BINDINGS, false)).toContain(
      'rotateClockwise',
    );
    expect(searchShortcutActions('⌥P', { ...DEFAULT_SHORTCUT_BINDINGS, fill: 'alt+p' }, true)).toEqual([
      'fill',
    ]);
    expect(searchShortcutActions('Ctrl+2', DEFAULT_SHORTCUT_BINDINGS, false)).toEqual(['fill']);
    expect(searchShortcutActions('inconnue', DEFAULT_SHORTCUT_BINDINGS, true)).toEqual([]);
  });
  it('limits Photo inspection and Canvas history to their working modes', () => {
    expect(shortcutAvailableInLayout('fill', 'grid')).toBe(false);
    expect(shortcutAvailableInLayout('fill', 'compare')).toBe(false);
    expect(shortcutAvailableInLayout('fill', 'focus')).toBe(true);
    expect(shortcutAvailableInLayout('nextImage', 'compare')).toBe(true);
    expect(shortcutAvailableInLayout('undoCanvas', 'focus')).toBe(false);
    expect(shortcutAvailableInLayout('undoCanvas', 'canvas')).toBe(true);
  });
});
