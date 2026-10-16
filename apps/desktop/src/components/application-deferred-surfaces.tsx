import type { BrowseAsset, LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { lazy, Suspense } from 'react';

import type { DiagnosticRuntimeSnapshot } from '../diagnostics/diagnostic-report';
import type { LibrarySearchScopeKind, LibrarySearchState } from '../hooks/use-library-search';
import type { PaletteCommand } from './command-palette-model';
import { DeferredSurfaceFallback } from './deferred-surface-fallback';
import type { EditableShortcutAction, ShortcutBindings } from '../shortcut-bindings';
import type { ChromePreset, ThemeStyle, UiPreferences } from '../stores/use-ui-store';

const LazyCommandPalette = lazy(() =>
  import('./command-palette').then(({ CommandPalette }) => ({ default: CommandPalette })),
);
const LazyDiagnosticConsole = lazy(() =>
  import('./diagnostic-console').then(({ DiagnosticConsole }) => ({ default: DiagnosticConsole })),
);
const LazyPreferencesPanel = lazy(() =>
  import('./preferences-panel').then(({ PreferencesPanel }) => ({ default: PreferencesPanel })),
);
const LazyShortcutHelpDialog = lazy(() =>
  import('./shortcut-help-dialog').then(({ ShortcutHelpDialog }) => ({ default: ShortcutHelpDialog })),
);

const EMPTY_SEARCH_SOURCES: ReadonlyArray<{ readonly rootId: string; readonly name: string }> = [];

interface ApplicationDeferredSurfacesProps {
  readonly diagnosticConsoleOpen: boolean;
  readonly diagnosticSnapshot: DiagnosticRuntimeSnapshot;
  readonly commandPaletteOpen: boolean;
  readonly searchOnly: boolean;
  readonly preferencesOpen: boolean;
  readonly shortcutHelpOpen: boolean;
  readonly shortcutBindings: ShortcutBindings;
  readonly preferences: UiPreferences;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly layoutMode: LayoutMode;
  readonly query: string;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly rootAvailable: boolean;
  readonly sourceSearch?: boolean;
  readonly searchSourceNames?: ReadonlyArray<{ readonly rootId: string; readonly name: string }>;
  readonly librarySearch: LibrarySearchState;
  readonly searchScope: LibrarySearchScopeKind;
  readonly onSearchScopeChange: (scope: LibrarySearchScopeKind) => void;
  readonly onCloseDiagnosticConsole: () => void;
  readonly onPaletteOpenChange: (open: boolean) => void;
  readonly onQueryChange: (query: string) => void;
  readonly onRunCommand: (command: PaletteCommand) => void;
  readonly onOpenAsset: (asset: BrowseAsset) => void;
  readonly onPreferencesOpenChange: (open: boolean) => void;
  readonly onShortcutHelpOpenChange: (open: boolean) => void;
  readonly onUpdatePreferences: (preferences: Partial<UiPreferences>) => void;
  readonly onSetShortcut: (action: EditableShortcutAction, shortcut: string) => void;
  readonly onApplyChromePreset: (preset: ChromePreset) => void;
  readonly onResetPreferences: () => void;
}

export function ApplicationDeferredSurfaces({
  diagnosticConsoleOpen,
  diagnosticSnapshot,
  commandPaletteOpen,
  searchOnly,
  preferencesOpen,
  shortcutHelpOpen,
  shortcutBindings,
  preferences,
  theme,
  themeStyle,
  layoutMode,
  query,
  commands,
  rootAvailable,
  sourceSearch = false,
  searchSourceNames = EMPTY_SEARCH_SOURCES,
  librarySearch,
  searchScope,
  onSearchScopeChange,
  onCloseDiagnosticConsole,
  onPaletteOpenChange,
  onQueryChange,
  onRunCommand,
  onOpenAsset,
  onPreferencesOpenChange,
  onShortcutHelpOpenChange,
  onUpdatePreferences,
  onSetShortcut,
  onApplyChromePreset,
  onResetPreferences,
}: ApplicationDeferredSurfacesProps) {
  return (
    <>
      {diagnosticConsoleOpen ? (
        <Suspense fallback={<DeferredSurfaceFallback label="Chargement du journal…" />}>
          <LazyDiagnosticConsole snapshot={diagnosticSnapshot} onClose={onCloseDiagnosticConsole} />
        </Suspense>
      ) : null}

      {commandPaletteOpen ? (
        <Suspense
          fallback={
            <DeferredSurfaceFallback
              overlay
              label="Chargement de la palette…"
              onCancel={() => onPaletteOpenChange(false)}
            />
          }
        >
          <LazyCommandPalette
            open
            searchOnly={searchOnly}
            theme={theme}
            themeStyle={themeStyle}
            query={query}
            commands={commands}
            rootAvailable={rootAvailable}
            sourceSearch={sourceSearch}
            searchSourceNames={searchSourceNames}
            librarySearch={librarySearch}
            searchScope={searchScope}
            onSearchScopeChange={onSearchScopeChange}
            onOpenChange={onPaletteOpenChange}
            onQueryChange={onQueryChange}
            onRunCommand={onRunCommand}
            onOpenAsset={onOpenAsset}
          />
        </Suspense>
      ) : null}

      {preferencesOpen ? (
        <Suspense
          fallback={
            <DeferredSurfaceFallback
              overlay
              label="Chargement des préférences…"
              onCancel={() => onPreferencesOpenChange(false)}
            />
          }
        >
          <LazyPreferencesPanel
            open
            preferences={preferences}
            onOpenChange={onPreferencesOpenChange}
            onUpdate={onUpdatePreferences}
            onSetShortcut={onSetShortcut}
            onApplyChromePreset={onApplyChromePreset}
            onReset={onResetPreferences}
          />
        </Suspense>
      ) : null}

      {shortcutHelpOpen ? (
        <Suspense
          fallback={
            <DeferredSurfaceFallback
              overlay
              label="Chargement de l’aide…"
              onCancel={() => onShortcutHelpOpenChange(false)}
            />
          }
        >
          <LazyShortcutHelpDialog
            open
            layoutMode={layoutMode}
            theme={theme}
            themeStyle={themeStyle}
            shortcutBindings={shortcutBindings}
            onOpenChange={onShortcutHelpOpenChange}
          />
        </Suspense>
      ) : null}
    </>
  );
}
