import { describe, expect, it, vi } from 'vitest';

import { DEFAULT_SHORTCUT_BINDINGS } from '../shortcut-bindings';
import { usePaletteCommands, type UsePaletteCommandsOptions } from './use-palette-commands';

vi.mock('react', () => ({
  useMemo: <T>(factory: () => T) => factory(),
}));

function options(overrides: Partial<UsePaletteCommandsOptions> = {}): UsePaletteCommandsOptions {
  return {
    query: '',
    layoutMode: 'grid',
    interfaceMode: 'gallery',
    theme: 'dark',
    sidebarVisible: true,
    inspectorVisible: false,
    diagnosticConsoleOpen: false,
    renameActive: false,
    rootAvailable: false,
    selectedCount: 0,
    shortcutBindings: DEFAULT_SHORTCUT_BINDINGS,
    onOpenFolder: vi.fn<() => void>(),
    onOpenImage: vi.fn<() => void>(),
    onOpenSamples: vi.fn<() => void>(),
    onRestartMediaWorker: vi.fn<() => void>(),
    onSetLayoutMode: vi.fn<() => void>(),
    onSetInterfaceMode: vi.fn<() => void>(),
    onEnterCompare: vi.fn<() => void>(),
    onExitCompare: vi.fn<() => void>(),
    onEnterFocus: vi.fn<() => void>(),
    onExitFocus: vi.fn<() => void>(),
    onSelectAll: vi.fn<() => void>(),
    onOpenRename: vi.fn<() => void>(),
    onResetCamera: vi.fn<() => void>(),
    onRotate: vi.fn<() => void>(),
    onSetCrop: vi.fn<() => void>(),
    onToggleSidebar: vi.fn<() => void>(),
    onToggleInspector: vi.fn<() => void>(),
    onSetTheme: vi.fn<() => void>(),
    onToggleDiagnosticConsole: vi.fn<() => void>(),
    ...overrides,
  };
}

describe('usePaletteCommands', () => {
  it('limits an empty query to four relevant actions and keeps diagnostics searchable', () => {
    const idle = usePaletteCommands(options());
    expect(idle).toHaveLength(4);
    expect(idle.map((command) => command.id)).toEqual(['open-image', 'open-folder', 'open-samples', 'theme']);
    const searched = usePaletteCommands(options({ query: 'journal' }));
    expect(searched.map((command) => command.id)).toEqual(['diagnostic-console']);
    expect(searched[0]?.group).toBe('Avancé');
  });

  it('does not offer rotation or Focus without a selected image', () => {
    const searched = usePaletteCommands(options({ query: 'tourner', rootAvailable: true }));
    expect(searched.find((command) => command.id === 'rotate-clockwise')?.disabled).toBe(true);
    const focus = usePaletteCommands(options({ query: 'Photo', rootAvailable: true, selectedCount: 0 }));
    expect(focus.find((command) => command.id === 'focus')?.disabled).toBe(true);
    const ready = usePaletteCommands(options({ query: 'tourner', rootAvailable: true, selectedCount: 1 }));
    expect(ready.find((command) => command.id === 'rotate-clockwise')?.disabled).toBe(false);
  });
});
