import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { create } from 'zustand';

type BrowseLayoutMode = Extract<LayoutMode, 'grid' | 'canvas'>;
type FocusReturnMode = BrowseLayoutMode | 'compare';
export type InterfaceMode = 'gallery' | 'spatial';

const INTERFACE_MODE_STORAGE_KEY = 'infinite-viewer.interface-mode';

export function parseInterfaceMode(value: string | null): InterfaceMode {
  return value === 'spatial' ? 'spatial' : 'gallery';
}

function readInterfaceMode(): InterfaceMode {
  if (typeof window === 'undefined') return 'gallery';
  try {
    return parseInterfaceMode(window.localStorage.getItem(INTERFACE_MODE_STORAGE_KEY));
  } catch {
    return 'gallery';
  }
}

function writeInterfaceMode(interfaceMode: InterfaceMode): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(INTERFACE_MODE_STORAGE_KEY, interfaceMode);
  } catch {
    // The visual preference remains valid for this session when storage is unavailable.
  }
}

interface UiState {
  readonly layoutMode: LayoutMode;
  readonly browseLayoutMode: BrowseLayoutMode;
  readonly focusReturnMode: FocusReturnMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly commandPaletteOpen: boolean;
  readonly diagnosticConsoleOpen: boolean;
  readonly setLayoutMode: (layoutMode: BrowseLayoutMode) => void;
  readonly setInterfaceMode: (interfaceMode: InterfaceMode) => void;
  readonly toggleInterfaceMode: () => void;
  readonly enterCompare: () => void;
  readonly exitCompare: () => void;
  readonly enterFocus: () => void;
  readonly exitFocus: () => void;
  readonly setTheme: (theme: ThemeMode) => void;
  readonly toggleSidebar: () => void;
  readonly toggleInspector: () => void;
  readonly setCommandPaletteOpen: (commandPaletteOpen: boolean) => void;
  readonly setDiagnosticConsoleOpen: (diagnosticConsoleOpen: boolean) => void;
  readonly toggleDiagnosticConsole: () => void;
}

export const useUiStore = create<UiState>((set) => ({
  layoutMode: 'grid',
  browseLayoutMode: 'grid',
  focusReturnMode: 'grid',
  interfaceMode: readInterfaceMode(),
  theme: 'dark',
  sidebarVisible: true,
  inspectorVisible: true,
  commandPaletteOpen: false,
  diagnosticConsoleOpen: false,
  setLayoutMode: (layoutMode) =>
    set({ layoutMode, browseLayoutMode: layoutMode, focusReturnMode: layoutMode }),
  setInterfaceMode: (interfaceMode) => {
    writeInterfaceMode(interfaceMode);
    set({ interfaceMode });
  },
  toggleInterfaceMode: () =>
    set((state) => {
      const interfaceMode = state.interfaceMode === 'gallery' ? 'spatial' : 'gallery';
      writeInterfaceMode(interfaceMode);
      return { interfaceMode };
    }),
  enterCompare: () =>
    set((state) => ({
      layoutMode: 'compare',
      browseLayoutMode:
        state.layoutMode === 'grid' || state.layoutMode === 'canvas'
          ? state.layoutMode
          : state.browseLayoutMode,
    })),
  exitCompare: () => set((state) => ({ layoutMode: state.browseLayoutMode })),
  enterFocus: () =>
    set((state) => ({
      layoutMode: 'focus',
      focusReturnMode: state.layoutMode === 'compare' ? 'compare' : state.browseLayoutMode,
      browseLayoutMode:
        state.layoutMode === 'grid' || state.layoutMode === 'canvas'
          ? state.layoutMode
          : state.browseLayoutMode,
    })),
  exitFocus: () => set((state) => ({ layoutMode: state.focusReturnMode })),
  setTheme: (theme) => set({ theme }),
  toggleSidebar: () => set((state) => ({ sidebarVisible: !state.sidebarVisible })),
  toggleInspector: () => set((state) => ({ inspectorVisible: !state.inspectorVisible })),
  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setDiagnosticConsoleOpen: (diagnosticConsoleOpen) => set({ diagnosticConsoleOpen }),
  toggleDiagnosticConsole: () => set((state) => ({ diagnosticConsoleOpen: !state.diagnosticConsoleOpen })),
}));
