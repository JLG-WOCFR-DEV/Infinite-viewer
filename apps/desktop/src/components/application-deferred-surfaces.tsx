import type { BrowseAsset, ThemeMode } from '@infinite-viewer/contracts';
import { lazy, Suspense } from 'react';

import type { DiagnosticRuntimeSnapshot } from '../diagnostics/diagnostic-report';
import type { LibrarySearchState } from '../hooks/use-library-search';
import type { PaletteCommand } from './command-palette-model';
import { DeferredSurfaceFallback } from './deferred-surface-fallback';

const LazyCommandPalette = lazy(() =>
  import('./command-palette').then(({ CommandPalette }) => ({ default: CommandPalette })),
);
const LazyDiagnosticConsole = lazy(() =>
  import('./diagnostic-console').then(({ DiagnosticConsole }) => ({ default: DiagnosticConsole })),
);

interface ApplicationDeferredSurfacesProps {
  readonly diagnosticConsoleOpen: boolean;
  readonly diagnosticSnapshot: DiagnosticRuntimeSnapshot;
  readonly commandPaletteOpen: boolean;
  readonly theme: ThemeMode;
  readonly query: string;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly rootAvailable: boolean;
  readonly librarySearch: LibrarySearchState;
  readonly onPaletteOpenChange: (open: boolean) => void;
  readonly onQueryChange: (query: string) => void;
  readonly onRunCommand: (command: PaletteCommand) => void;
  readonly onOpenAsset: (asset: BrowseAsset) => void;
}

export function ApplicationDeferredSurfaces({
  diagnosticConsoleOpen,
  diagnosticSnapshot,
  commandPaletteOpen,
  theme,
  query,
  commands,
  rootAvailable,
  librarySearch,
  onPaletteOpenChange,
  onQueryChange,
  onRunCommand,
  onOpenAsset,
}: ApplicationDeferredSurfacesProps) {
  return (
    <>
      {diagnosticConsoleOpen ? (
        <Suspense fallback={<DeferredSurfaceFallback label="Chargement du journal…" />}>
          <LazyDiagnosticConsole snapshot={diagnosticSnapshot} />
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
    </>
  );
}
