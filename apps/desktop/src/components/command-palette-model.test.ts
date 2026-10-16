import { describe, expect, it } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import {
  filterPaletteCommands,
  groupPaletteItems,
  isPaletteCommandAvailable,
  paletteShortcutMeta,
  PALETTE_ADVANCED_GROUP,
  suggestPaletteCommandIds,
  visiblePaletteCommands,
  type PaletteCommand,
} from './command-palette-model';

function command(id: string, group = 'Interface'): PaletteCommand {
  return { id, label: id, group, meta: '', icon: null, run: () => undefined };
}

const catalog: ReadonlyArray<PaletteCommand> = [
  command('open-image', 'Bibliothèque'),
  command('open-folder', 'Bibliothèque'),
  command('open-samples', 'Bibliothèque'),
  command('restart-media-worker', PALETTE_ADVANCED_GROUP),
  command('grid', 'Disposition'),
  command('canvas', 'Disposition'),
  command('compare', 'Disposition'),
  command('focus', 'Disposition'),
  command('theme', 'Interface'),
  command('diagnostic-console', PALETTE_ADVANCED_GROUP),
  command('rotate-clockwise', 'Géométrie'),
];

describe('palette command catalog', () => {
  it('shows the platform shortcuts for opening files and folders', () => {
    expect(paletteShortcutMeta('open-image', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('⌘O');
    expect(paletteShortcutMeta('open-folder', DEFAULT_SHORTCUT_BINDINGS, false)).toBe('Ctrl+Maj+O');
  });
  it('suggests four home actions and hides diagnostics until a query exists', () => {
    expect(suggestPaletteCommandIds({ rootAvailable: false, layoutMode: 'grid' })).toEqual([
      'open-image',
      'open-folder',
      'open-samples',
      'theme',
    ]);
    const idle = visiblePaletteCommands(catalog, '', { rootAvailable: false, layoutMode: 'grid' });
    expect(idle).toHaveLength(4);
    expect(idle.map((item) => item.id)).not.toContain('restart-media-worker');
    expect(idle.map((item) => item.id)).not.toContain('diagnostic-console');
  });

  it('keeps rename out of the idle suggestions until the query matches its label', () => {
    const withRename = [
      ...catalog,
      { ...command('rename-selection', 'Sélection'), label: 'Renommer la sélection' },
    ];
    for (const rootAvailable of [false, true]) {
      expect(
        visiblePaletteCommands(withRename, '', { rootAvailable, layoutMode: 'grid' }).map((item) => item.id),
      ).not.toContain('rename-selection');
    }
    expect(suggestPaletteCommandIds({ rootAvailable: true, layoutMode: 'grid' })).toEqual([
      'focus',
      'compare',
      'open-folder',
      'canvas',
    ]);
    expect(
      visiblePaletteCommands(withRename, 'Renommer', { rootAvailable: true, layoutMode: 'grid' }).map(
        (item) => item.id,
      ),
    ).toEqual(['rename-selection']);
  });

  it('keeps every matching command, grouped, once the user searches', () => {
    const found = filterPaletteCommands(catalog, 'worker');
    expect(found.map((item) => item.id)).toEqual(['restart-media-worker']);
    const groups = groupPaletteItems(
      visiblePaletteCommands(catalog, 'diagnostic', { rootAvailable: true, layoutMode: 'grid' }).map(
        (item) => ({
          id: item.id,
          label: item.label,
          group: item.group,
          disabled: false,
          command: item,
        }),
      ),
    );
    expect(groups.map((group) => group.value)).toEqual([PALETTE_ADVANCED_GROUP]);
  });

  it('disables Photo, rotation and crop without a target', () => {
    const empty = {
      selectedCount: 0,
      rootAvailable: true,
      renameActive: false,
      layoutMode: 'grid' as const,
    };
    expect(isPaletteCommandAvailable('focus', empty)).toBe(false);
    expect(isPaletteCommandAvailable('rotate-clockwise', empty)).toBe(false);
    expect(isPaletteCommandAvailable('crop-square', empty)).toBe(false);
    expect(isPaletteCommandAvailable('compare', empty)).toBe(false);
    expect(isPaletteCommandAvailable('rotate-clockwise', { ...empty, selectedCount: 1 })).toBe(true);
    expect(isPaletteCommandAvailable('focus', { ...empty, selectedCount: 1 })).toBe(true);
    expect(isPaletteCommandAvailable('reveal-in-file-manager', empty)).toBe(false);
    expect(isPaletteCommandAvailable('open-default', empty)).toBe(false);
    expect(isPaletteCommandAvailable('open-with', empty)).toBe(false);
    expect(isPaletteCommandAvailable('copy-selection-path', { ...empty, selectedCount: 1 })).toBe(true);
    expect(isPaletteCommandAvailable('open-default', { ...empty, selectedCount: 1 })).toBe(true);
    expect(isPaletteCommandAvailable('open-with', { ...empty, selectedCount: 1 })).toBe(true);
    expect(isPaletteCommandAvailable('rename-selection', empty)).toBe(false);
    expect(isPaletteCommandAvailable('rename-selection', { ...empty, selectedCount: 2 })).toBe(true);
    expect(
      isPaletteCommandAvailable('rename-selection', { ...empty, selectedCount: 2, rootAvailable: false }),
    ).toBe(false);
    expect(isPaletteCommandAvailable('slideshow', empty)).toBe(false);
    expect(isPaletteCommandAvailable('slideshow', { ...empty, selectedCount: 1 })).toBe(true);
    expect(
      isPaletteCommandAvailable('slideshow', { ...empty, selectedCount: 1, layoutMode: 'compare' }),
    ).toBe(false);
  });

  it('offers 100 % only in Photo and labels the fixed inspect shortcuts', () => {
    const grid = { selectedCount: 1, rootAvailable: true, renameActive: false, layoutMode: 'grid' as const };
    expect(isPaletteCommandAvailable('focus-actual-size', grid)).toBe(false);
    expect(isPaletteCommandAvailable('focus-actual-size', { ...grid, layoutMode: 'focus' })).toBe(true);
    expect(paletteShortcutMeta('reset-camera', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('⌘0');
    expect(paletteShortcutMeta('focus-actual-size', DEFAULT_SHORTCUT_BINDINGS, false)).toBe('Ctrl+1');
    expect(paletteShortcutMeta('toggle-fullscreen', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('⌃⌘F');
    expect(paletteShortcutMeta('reveal-in-file-manager', DEFAULT_SHORTCUT_BINDINGS, false)).toBe(
      'Ctrl+Alt+R',
    );
    expect(paletteShortcutMeta('inspector', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('I');
    expect(paletteShortcutMeta('slideshow', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('S');
    expect(paletteShortcutMeta('shortcut-help', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('?');
  });

  it('uses the registered shortcut labels', () => {
    expect(paletteShortcutMeta('focus', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('↵');
    expect(
      paletteShortcutMeta(
        'rotate-clockwise',
        { ...DEFAULT_SHORTCUT_BINDINGS, rotateClockwise: 'primary+r' },
        false,
      ),
    ).toBe('Ctrl+R');
  });

  it('keeps the diagnostic and preferences labels on the fixed registry binding', () => {
    const customized = { ...DEFAULT_SHORTCUT_BINDINGS, toggleFavorite: 'j' };
    expect(paletteShortcutMeta('diagnostic-console', customized, true)).toBe('⌥⌘J');
    expect(paletteShortcutMeta('diagnostic-console', customized, false)).toBe('Ctrl+Alt+J');
    expect(paletteShortcutMeta('preferences', customized, true)).toBe('⌘,');
    expect(paletteShortcutMeta('preferences', customized, false)).toBe('Ctrl+,');
  });
});
