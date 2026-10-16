import type { RecentLibrarySummary } from '@infinite-viewer/contracts';
import * as stylex from '@stylexjs/stylex';
import { Folder, FolderPlus, Images } from 'lucide-react';

import type { SourceManagementSnapshot } from '../source-management';
import type { InterfaceMode } from '../stores/use-ui-store';
import { librarySidebarStyles as styles } from './library-sidebar.stylex';
import { SourceScanOptions, type SourceScanScopeControl } from './source-scan-options';

export interface SourceManagementControl extends SourceManagementSnapshot {
  readonly available: boolean;
  readonly removalBlocked: boolean;
  readonly add: () => Promise<void>;
  readonly remove: (rootId: string) => Promise<void>;
  readonly refresh: () => Promise<void>;
}

interface LibrarySourcesProps {
  readonly aggregateActive?: boolean;
  readonly onOpenAllSources?: () => void;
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
  readonly scanScope: SourceScanScopeControl;
  readonly sourceManagement: SourceManagementControl;
}

function displayRootName(rootPath: string): string {
  const segments = rootPath.split(/[\\/]/).filter(Boolean);
  return segments.at(-1) ?? rootPath;
}

export function LibrarySources({
  aggregateActive = false,
  onOpenAllSources,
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
  scanScope,
  sourceManagement,
}: LibrarySourcesProps) {
  const selected = sourceManagement.available;
  const recentById = new Map(recentLibraries.map((library) => [library.rootId.toLowerCase(), library]));
  const sources = selected
    ? sourceManagement.sources.map((source) => ({
        rootId: source.rootId,
        name: source.name,
        rootPath: recentById.get(source.rootId.toLowerCase())?.rootPath ?? source.name,
        total:
          rootId === source.rootId
            ? catalogTotal
            : (recentById.get(source.rootId.toLowerCase())?.total ?? null),
        available: source.available,
        chosen: true,
      }))
    : recentLibraries.map((library) => ({
        ...library,
        name: displayRootName(library.rootPath),
        available: true,
        chosen: false,
      }));
  if (rootId && rootPath && !sources.some((source) => source.rootId.toLowerCase() === rootId.toLowerCase())) {
    sources.unshift({
      rootId,
      rootPath,
      total: catalogTotal,
      name: displayRootName(rootPath),
      available: true,
      chosen: false,
    });
  }
  const choosing = sourceManagement.stage === 'choosing' || sourceManagement.stage === 'preparing';
  const sourceBusy = sourceManagement.stage !== 'idle';

  return (
    <section {...stylex.props(styles.section, interfaceMode === 'spatial' && styles.spatialSection)}>
      <p {...stylex.props(styles.sectionLabel)}>Dossiers</p>
      <div {...stylex.props(styles.navList)} aria-busy={sourceManagement.loading || recentLibrariesLoading}>
        {selected && onOpenAllSources && (
          <button
            type="button"
            data-testid="library-all-sources"
            aria-current={aggregateActive ? 'page' : undefined}
            {...stylex.props(styles.navItem, aggregateActive && styles.activeItem)}
            disabled={
              openDisabled ||
              sourceManagement.loading ||
              sourceBusy ||
              sourceManagement.removingRootId !== null ||
              sourceManagement.sources.length === 0
            }
            onClick={onOpenAllSources}
          >
            <Images size={13} strokeWidth={1.7} aria-hidden="true" {...stylex.props(styles.sourceIcon)} />
            <span {...stylex.props(styles.sourcePath)}>Toutes les sources</span>
            <span {...stylex.props(styles.count)}>
              {aggregateActive
                ? catalogTotal.toLocaleString('fr-FR')
                : sourceManagement.sources.length.toLocaleString('fr-FR')}
            </span>
          </button>
        )}
        {sources.map((library) => {
          const active = rootId?.toLowerCase() === library.rootId.toLowerCase();
          const showOptions = library.chosen || (active && (!selected || scanScope.settings !== null));
          const activity = sourceManagement.scans.find((scan) => scan.rootId === library.rootId);
          const scanning = activity?.state === 'queued' || activity?.state === 'scanning';
          const removing = sourceManagement.removingRootId === library.rootId;
          const switching = switchingRootId?.toLowerCase() === library.rootId.toLowerCase();
          return (
            <div
              key={library.rootId}
              {...stylex.props(styles.sourceRow, showOptions && styles.collectionRow)}
            >
              <button
                type="button"
                data-testid={`library-source-${library.rootId}`}
                aria-current={active ? 'page' : undefined}
                aria-label={`${active ? 'Dossier actif' : 'Ouvrir le dossier'} ${library.name}${library.total === null || library.total === 0 ? '' : `, ${library.total.toLocaleString('fr-FR')} images`}${library.available ? '' : ', indisponible'}`}
                aria-busy={switching || removing || scanning}
                title={activity?.error ?? library.rootPath}
                {...stylex.props(styles.navItem, active && styles.activeItem)}
                disabled={
                  openDisabled ||
                  switchingRootId !== null ||
                  choosing ||
                  sourceManagement.removingRootId !== null ||
                  !library.available
                }
                onClick={() => {
                  if (!active) onSwitchLibrary(library.rootId);
                }}
              >
                {active ? (
                  <span {...stylex.props(styles.activeMarker)} aria-hidden="true" />
                ) : (
                  <Folder
                    size={13}
                    strokeWidth={1.7}
                    aria-hidden="true"
                    {...stylex.props(styles.sourceIcon)}
                  />
                )}
                <span {...stylex.props(styles.sourcePath)}>{library.name}</span>
                <span {...stylex.props(styles.count)}>
                  {removing
                    ? 'Retrait…'
                    : switching
                      ? 'Ouverture…'
                      : !library.available
                        ? 'Indisponible'
                        : activity?.state === 'queued'
                          ? 'En attente'
                          : activity?.state === 'scanning'
                            ? 'Analyse…'
                            : activity?.state === 'error'
                              ? 'Échec'
                              : (library.total?.toLocaleString('fr-FR') ?? '')}
                </span>
              </button>
              {showOptions ? (
                <SourceScanOptions
                  sourceName={library.name}
                  disabled={
                    sourceManagement.removalBlocked || switchingRootId !== null || choosing || removing
                  }
                  settingsDisabled={openDisabled || (active && scanning)}
                  scope={active ? scanScope : null}
                  sourceId={library.rootId}
                  {...(library.chosen
                    ? { onRemove: () => void sourceManagement.remove(library.rootId) }
                    : {})}
                />
              ) : null}
            </div>
          );
        })}
        {recentLibrariesLoading && sources.length === 0 ? (
          <output {...stylex.props(styles.sourceStatus)}>Chargement des bibliothèques…</output>
        ) : null}
        {sourceManagement.error || recentLibrariesError ? (
          <p
            data-testid="source-management-error"
            role="alert"
            {...stylex.props(styles.sourceStatus, styles.sourceError)}
          >
            {sourceManagement.error ?? 'Sources indisponibles'}
          </p>
        ) : null}
        {sourceManagement.error ||
        (selected && sourceManagement.sources.some((source) => !source.available)) ? (
          <button
            type="button"
            data-testid="source-list-retry"
            disabled={sourceManagement.loading || sourceBusy || sourceManagement.removingRootId !== null}
            onClick={() => void sourceManagement.refresh()}
            {...stylex.props(styles.navItem)}
          >
            {sourceManagement.error ? 'Réessayer' : 'Vérifier les dossiers'}
          </button>
        ) : null}
        <button
          type="button"
          data-testid="library-add-folder"
          {...stylex.props(styles.navItem)}
          disabled={
            openDisabled || switchingRootId !== null || sourceBusy || sourceManagement.removingRootId !== null
          }
          onClick={onOpenFolder}
        >
          <FolderPlus size={14} strokeWidth={1.7} aria-hidden="true" />{' '}
          {selected ? 'Ajouter des dossiers' : 'Ajouter un dossier'}
        </button>
      </div>
    </section>
  );
}
