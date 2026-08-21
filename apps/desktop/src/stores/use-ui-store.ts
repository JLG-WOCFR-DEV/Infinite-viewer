import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { create } from 'zustand';

type BrowseLayoutMode = Exclude<LayoutMode, 'focus'>;

interface UiState {
  readonly layoutMode: LayoutMode;
  readonly browseLayoutMode: BrowseLayoutMode;
  readonly theme: ThemeMode;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly commandPaletteOpen: boolean;
  readonly diagnosticConsoleOpen: boolean;
  readonly setLayoutMode: (layoutMode: BrowseLayoutMode) => void;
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
  theme: 'dark',
  sidebarVisible: true,
  inspectorVisible: true,
  commandPaletteOpen: false,
  diagnosticConsoleOpen: true,
  setLayoutMode: (layoutMode) => set({ layoutMode, browseLayoutMode: layoutMode }),
  enterFocus: () =>
    set((state) => ({
      layoutMode: 'focus',
      browseLayoutMode: state.layoutMode === 'focus' ? state.browseLayoutMode : state.layoutMode,
    })),
  exitFocus: () => set((state) => ({ layoutMode: state.browseLayoutMode })),
  setTheme: (theme) => set({ theme }),
  toggleSidebar: () => set((state) => ({ sidebarVisible: !state.sidebarVisible })),
  toggleInspector: () => set((state) => ({ inspectorVisible: !state.inspectorVisible })),
  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setDiagnosticConsoleOpen: (diagnosticConsoleOpen) => set({ diagnosticConsoleOpen }),
  toggleDiagnosticConsole: () => set((state) => ({ diagnosticConsoleOpen: !state.diagnosticConsoleOpen })),
}));
