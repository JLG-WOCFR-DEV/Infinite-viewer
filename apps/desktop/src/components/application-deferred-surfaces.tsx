import type { BrowseAsset, LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { lazy, Suspense, useEffect, useState, type ComponentProps } from 'react';

import type { DiagnosticRuntimeSnapshot } from '../diagnostics/diagnostic-report';
import type { LibrarySearchScopeKind, LibrarySearchState } from '../hooks/use-library-search';
import type { PaletteCommand } from './command-palette-model';
import { DeferredSurfaceFallback } from './deferred-surface-fallback';
import type { EditableShortcutAction, ShortcutBindings } from '../shortcut-bindings';
import type { ChromePreset, ThemeStyle, UiPreferences } from '../stores/use-ui-store';

let readyCommandPalette: typeof import('./command-palette').CommandPalette | undefined;
const loadCommandPalette = () =>
  import('./command-palette').then(({ CommandPalette }) => {
    readyCommandPalette = CommandPalette;
    return { default: CommandPalette };
  });
const LazyCommandPalette = lazy(loadCommandPalette);
const LazyDiagnosticConsole = lazy(() =>
  import('./diagnostic-console').then(({ DiagnosticConsole }) => ({ default: DiagnosticConsole })),
);
let readyPreferencesPanel: typeof import('./preferences-panel').PreferencesPanel | undefined;
const loadPreferencesPanel = () =>
  import('./preferences-panel').then(({ PreferencesPanel }) => {
    readyPreferencesPanel = PreferencesPanel;
    return { default: PreferencesPanel };
  });
const LazyPreferencesPanel = lazy(loadPreferencesPanel);
let readyShortcutHelpDialog: typeof import('./shortcut-help-dialog').ShortcutHelpDialog | undefined;
const loadShortcutHelpDialog = () =>
  import('./shortcut-help-dialog').then(({ ShortcutHelpDialog }) => {
    readyShortcutHelpDialog = ShortcutHelpDialog;
    return { default: ShortcutHelpDialog };
  });
const LazyShortcutHelpDialog = lazy(loadShortcutHelpDialog);

// Choose once per opening so a cold-to-ready transition cannot remount an active dialog.
function PreloadedCommandPalette(props: ComponentProps<typeof LazyCommandPalette>) {
  const [Component] = useState(() => readyCommandPalette ?? LazyCommandPalette);
  return <Component {...props} />;
}
function PreloadedPreferencesPanel(props: ComponentProps<typeof LazyPreferencesPanel>) {
  const [Component] = useState(() => readyPreferencesPanel ?? LazyPreferencesPanel);
  return <Component {...props} />;
}
function PreloadedShortcutHelpDialog(props: ComponentProps<typeof LazyShortcutHelpDialog>) {
  const [Component] = useState(() => readyShortcutHelpDialog ?? LazyShortcutHelpDialog);
  return <Component {...props} />;
}

/** Warm a surface after commit and cancel pending work when it leaves first. */
export function DeferredSurfacePreload({ preload }: { readonly preload: () => void }) {
  useEffect(() => {
    if (typeof requestIdleCallback === 'function') {
      const handle = requestIdleCallback(preload, { timeout: 1000 });
      return () => cancelIdleCallback(handle);
    }
    const handle = setTimeout(preload, 0);
    return () => clearTimeout(handle);
  }, [preload]);
  return null;
}

function preloadKeyboardSurfaces() {
  // A failed speculative load must not become an unhandled rejection.
  void Promise.allSettled([loadCommandPalette(), loadPreferencesPanel(), loadShortcutHelpDialog()]);
}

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
      <DeferredSurfacePreload preload={preloadKeyboardSurfaces} />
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
          <PreloadedCommandPalette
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
          <PreloadedPreferencesPanel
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
          <PreloadedShortcutHelpDialog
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
