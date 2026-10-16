import { afterEach, describe, expect, it } from 'vitest';

import {
  beginExclusiveCommand,
  nativeMenuAcceleratorForAction,
  nativeMenuActionEnabled,
  nativeMenuSyncPayload,
  resetExclusiveCommandForTests,
  type NativeMenuAvailabilityContext,
} from './native-menu-model';
import { DEFAULT_SHORTCUT_BINDINGS } from './shortcut-bindings';

function context(overrides: Partial<NativeMenuAvailabilityContext> = {}): NativeMenuAvailabilityContext {
  return {
    rootAvailable: true,
    selectedCount: 1,
    layoutMode: 'grid',
    modalOpen: false,
    commandPaletteOpen: false,
    shortcutHelpOpen: false,
    ...overrides,
  };
}

describe('native menu model', () => {
  afterEach(() => resetExclusiveCommandForTests());

  it('keeps file commands available without a library and disables target commands', () => {
    const empty = context({ rootAvailable: false, selectedCount: 0 });
    expect(nativeMenuActionEnabled('openImage', empty)).toBe(true);
    expect(nativeMenuActionEnabled('openFolder', empty)).toBe(true);
    expect(nativeMenuActionEnabled('reveal', empty)).toBe(false);
    expect(nativeMenuActionEnabled('trash', empty)).toBe(false);
    expect(nativeMenuActionEnabled('enterFocus', empty)).toBe(false);
  });

  it('disables opening a file dialog while a modal or the palette owns input', () => {
    expect(nativeMenuActionEnabled('openImage', context({ modalOpen: true }))).toBe(false);
    expect(nativeMenuActionEnabled('find', context({ commandPaletteOpen: true }))).toBe(false);
    expect(nativeMenuActionEnabled('preferences', context({ modalOpen: true }))).toBe(true);
  });

  it('limits Photo-only commands to the matching layout', () => {
    expect(nativeMenuActionEnabled('fill', context({ layoutMode: 'grid' }))).toBe(false);
    expect(nativeMenuActionEnabled('fill', context({ layoutMode: 'focus' }))).toBe(true);
    expect(nativeMenuActionEnabled('actual', context({ layoutMode: 'grid' }))).toBe(false);
    expect(nativeMenuActionEnabled('actual', context({ layoutMode: 'focus' }))).toBe(true);
    expect(nativeMenuActionEnabled('previousImage', context({ layoutMode: 'grid' }))).toBe(false);
    expect(nativeMenuActionEnabled('previousImage', context({ layoutMode: 'focus' }))).toBe(true);
    expect(nativeMenuActionEnabled('undoTrash', context({ layoutMode: 'grid' }))).toBe(false);
    expect(nativeMenuActionEnabled('undoTrash', context({ layoutMode: 'focus' }))).toBe(true);
    expect(nativeMenuActionEnabled('slideshow', context({ layoutMode: 'compare', selectedCount: 2 }))).toBe(
      false,
    );
  });

  it('formats registry accelerators and omits a shortcut for undo-trash', () => {
    expect(nativeMenuAcceleratorForAction('fill', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('CmdOrCtrl+2');
    expect(
      nativeMenuAcceleratorForAction('fill', { ...DEFAULT_SHORTCUT_BINDINGS, fill: 'shift+m' }, true),
    ).toBe('Shift+M');
    expect(nativeMenuAcceleratorForAction('openImage', DEFAULT_SHORTCUT_BINDINGS, true)).toBe('CmdOrCtrl+O');
    expect(nativeMenuAcceleratorForAction('openFolder', DEFAULT_SHORTCUT_BINDINGS, false)).toBe(
      'CmdOrCtrl+Shift+O',
    );
    expect(nativeMenuAcceleratorForAction('preferences', DEFAULT_SHORTCUT_BINDINGS, true)).toBe(
      'CmdOrCtrl+,',
    );
    expect(nativeMenuAcceleratorForAction('diagnostics', DEFAULT_SHORTCUT_BINDINGS, true)).toBe(
      'CmdOrCtrl+Alt+J',
    );
    expect(nativeMenuAcceleratorForAction('undoTrash', DEFAULT_SHORTCUT_BINDINGS, true)).toBeNull();
    expect(
      nativeMenuAcceleratorForAction('zoomIn', { ...DEFAULT_SHORTCUT_BINDINGS, zoomIn: ']' }, true),
    ).toBe(']');
    expect(
      nativeMenuAcceleratorForAction('zoomIn', { ...DEFAULT_SHORTCUT_BINDINGS, zoomIn: 'f' }, true),
    ).toBeNull();
  });

  it('syncs every custom item without polling camera state', () => {
    const payload = nativeMenuSyncPayload(context({ selectedCount: 0 }), DEFAULT_SHORTCUT_BINDINGS, true);
    expect(payload.find((item) => item.id === 'openImage')?.enabled).toBe(true);
    expect(payload.find((item) => item.id === 'reveal')?.enabled).toBe(false);
    expect(payload.find((item) => item.id === 'undoTrash')?.accelerator).toBeNull();
  });

  it('accepts a command once when the menu and keyboard fire together', () => {
    expect(beginExclusiveCommand('openImage', 10)).toBe(true);
    expect(beginExclusiveCommand('openImage', 40)).toBe(false);
    expect(beginExclusiveCommand('openFolder', 40)).toBe(true);
    expect(beginExclusiveCommand('openImage', 100)).toBe(true);
  });
});
