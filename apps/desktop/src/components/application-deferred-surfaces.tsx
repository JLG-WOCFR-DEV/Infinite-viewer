import type { BrowseAsset, ThemeMode } from '@infinite-viewer/contracts';
import { lazy, Suspense } from 'react';

import type { DiagnosticRuntimeSnapshot } from '../diagnostics/diagnostic-report';
import type { LibrarySearchState } from '../hooks/use-library-search';
import type { PaletteCommand } from './command-palette-model';
import { DeferredSurfaceFallback } from './deferred-surface-fallback';
import type { EditableShortcutAction } from '../shortcut-bindings';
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

interface ApplicationDeferredSurfacesProps {
  readonly diagnosticConsoleOpen: boolean;
  readonly diagnosticSnapshot: DiagnosticRuntimeSnapshot;
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly preferences: UiPreferences;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly query: string;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly rootAvailable: boolean;
  readonly librarySearch: LibrarySearchState;
  readonly onCloseDiagnosticConsole: () => void;
  readonly onPaletteOpenChange: (open: boolean) => void;
  readonly onQueryChange: (query: string) => void;
  readonly onRunCommand: (command: PaletteCommand) => void;
  readonly onOpenAsset: (asset: BrowseAsset) => void;
  readonly onPreferencesOpenChange: (open: boolean) => void;
  readonly onUpdatePreferences: (preferences: Partial<UiPreferences>) => void;
  readonly onSetShortcut: (action: EditableShortcutAction, shortcut: string) => void;
  readonly onApplyChromePreset: (preset: ChromePreset) => void;
  readonly onResetPreferences: () => void;
}

export function ApplicationDeferredSurfaces({
  diagnosticConsoleOpen,
  diagnosticSnapshot,
  commandPaletteOpen,
  preferencesOpen,
  preferences,
  theme,
  themeStyle,
  query,
  commands,
  rootAvailable,
  librarySearch,
  onCloseDiagnosticConsole,
  onPaletteOpenChange,
  onQueryChange,
  onRunCommand,
  onOpenAsset,
  onPreferencesOpenChange,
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
            theme={theme}
            themeStyle={themeStyle}
            query={query}
            commands={commands}
            rootAvailable={rootAvailable}
            librarySearch={librarySearch}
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
    </>
  );
}
