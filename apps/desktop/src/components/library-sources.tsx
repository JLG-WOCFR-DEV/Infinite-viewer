import type { RecentLibrarySummary } from '@infinite-viewer/contracts';
import * as stylex from '@stylexjs/stylex';
import { Folder, FolderPlus } from 'lucide-react';

import type { InterfaceMode } from '../stores/use-ui-store';
import { librarySidebarStyles as styles } from './library-sidebar.stylex';

interface LibrarySourcesProps {
  readonly interfaceMode: InterfaceMode;
  readonly rootId: string | null;
  readonly rootPath: string | null;
  readonly catalogTotal: number;
  readonly recentLibraries: ReadonlyArray<RecentLibrarySummary>;
  readonly recentLibrariesLoading: boolean;
  readonly recentLibrariesError: string | null;
  readonly switchingRootId: string | null;
  readonly openDisabled: boolean;
  readonly onOpenFolder: () => void;
  readonly onSwitchLibrary: (rootId: string) => void;
}

function displayRootName(rootPath: string): string {
  const segments = rootPath.split(/[\\/]/).filter(Boolean);
  return segments.at(-1) ?? rootPath;
}

export function LibrarySources({
  interfaceMode,
  rootId,
  rootPath,
  catalogTotal,
  recentLibraries,
  recentLibrariesLoading,
  recentLibrariesError,
  switchingRootId,
  openDisabled,
  onOpenFolder,
  onSwitchLibrary,
}: LibrarySourcesProps) {
  const currentSource = rootId && rootPath ? { rootId, rootPath, total: catalogTotal } : null;
  const currentSourceListed =
    currentSource !== null &&
    recentLibraries.some((library) => library.rootId.toLowerCase() === currentSource.rootId.toLowerCase());
  const sources =
    currentSource && !currentSourceListed ? [currentSource, ...recentLibraries] : recentLibraries;

  return (
    <section {...stylex.props(styles.section, interfaceMode === 'spatial' && styles.spatialSection)}>
      <p {...stylex.props(styles.sectionLabel)}>Dossiers</p>
      <div {...stylex.props(styles.navList)} aria-busy={recentLibrariesLoading}>
        {sources.map((library) => {
          const active = rootId?.toLowerCase() === library.rootId.toLowerCase();
          const switching = switchingRootId?.toLowerCase() === library.rootId.toLowerCase();
          return (
            <button
              key={library.rootId}
              type="button"
              data-testid={`library-source-${library.rootId}`}
              aria-current={active ? 'page' : undefined}
              aria-label={`${active ? 'Dossier actif' : 'Ouvrir le dossier'} ${displayRootName(library.rootPath)}${library.total === 0 ? '' : `, ${library.total.toLocaleString('fr-FR')} images`}`}
              aria-busy={switching}
              title={library.rootPath}
              {...stylex.props(styles.navItem, active && styles.activeItem)}
              disabled={openDisabled || switchingRootId !== null}
              onClick={() => {
                if (!active) onSwitchLibrary(library.rootId);
              }}
            >
              {active ? (
                <span {...stylex.props(styles.activeMarker)} aria-hidden="true" />
              ) : (
                <Folder size={13} strokeWidth={1.7} aria-hidden="true" {...stylex.props(styles.sourceIcon)} />
              )}
              <span {...stylex.props(styles.sourcePath)}>{displayRootName(library.rootPath)}</span>
              <span {...stylex.props(styles.count)}>
                {switching ? 'Ouverture…' : library.total.toLocaleString('fr-FR')}
              </span>
            </button>
          );
        })}
        {recentLibrariesLoading && sources.length === 0 ? (
          <output {...stylex.props(styles.sourceStatus)}>Chargement des bibliothèques…</output>
        ) : null}
        {recentLibrariesError ? (
          <p role="alert" {...stylex.props(styles.sourceStatus, styles.sourceError)}>
            Sources indisponibles
          </p>
        ) : null}
        <button
          type="button"
          data-testid="library-add-folder"
          {...stylex.props(styles.navItem)}
          disabled={openDisabled || switchingRootId !== null}
          onClick={onOpenFolder}
        >
          <FolderPlus size={14} strokeWidth={1.7} aria-hidden="true" /> Ajouter un dossier
        </button>
      </div>
    </section>
  );
}
