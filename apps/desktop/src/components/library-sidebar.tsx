import type {
  BrowseClassificationFilter,
  BrowseFolder,
  BrowseSort,
  ManualCollectionSummary,
  RecentLibrarySummary,
} from '@infinite-viewer/contracts';
import * as stylex from '@stylexjs/stylex';
import { Folder, Images, Minus, Plus, Trash2, X } from 'lucide-react';
import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type FormEvent,
  type SetStateAction,
  type ReactNode,
} from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';
import { BrowseFilters } from './browse-filters';
import { LibraryFolders } from './library-folders';
import { LibrarySources, type SourceManagementControl } from './library-sources';
import type { SourceScanScopeControl } from './source-scan-options';
import { librarySidebarStyles as styles } from './library-sidebar.stylex';

interface LibrarySidebarProps {
  readonly boardDocuments?: ReactNode;
  readonly aggregateActive?: boolean;
  readonly onOpenAllSources?: () => void;
  readonly visible: boolean;
  readonly interfaceMode: InterfaceMode;
  readonly collections: ReadonlyArray<ManualCollectionSummary>;
  readonly collectionsVisible: boolean;
  readonly activeCollectionId: string | null;
  readonly collectionsLoading: boolean;
  readonly collectionsError: string | null;
  readonly busyCollectionId: string | null;
  readonly selectedLocationCount: number;
  readonly favoritesVisible: boolean;
  readonly rootId: string | null;
  readonly rootPath: string | null;
  readonly recentLibraries: ReadonlyArray<RecentLibrarySummary>;
  readonly recentLibrariesLoading: boolean;
  readonly recentLibrariesError: string | null;
  readonly switchingRootId: string | null;
  readonly filter: BrowseClassificationFilter;
  readonly filteredTotal: number;
  readonly catalogTotal: number;
  readonly filterLoading: boolean;
  readonly filterError: string | null;
  readonly filterDisabled: boolean;
  readonly openDisabled: boolean;
  readonly setFilter: Dispatch<SetStateAction<BrowseClassificationFilter>>;
  readonly sort: BrowseSort;
  readonly setSort: (sort: BrowseSort) => void;
  readonly folders: ReadonlyArray<BrowseFolder>;
  readonly folderPrefix: string | null;
  readonly onSelectFolder: (prefix: string | null) => void;
  readonly onSelectCollection: (collectionId: string | null) => void;
  readonly onCreateCollection: (name: string) => Promise<boolean>;
  readonly onAddSelectionToCollection: (collectionId: string) => Promise<boolean>;
  readonly onRemoveSelectionFromCollection: (collectionId: string) => Promise<boolean>;
  readonly onDeleteCollection: (collectionId: string) => Promise<boolean>;
  readonly onOpenFolder: () => void;
  readonly onSwitchLibrary: (rootId: string) => void;
  readonly scanScope: SourceScanScopeControl;
  readonly sourceManagement: SourceManagementControl;
}

export function LibrarySidebar({
  boardDocuments,
  aggregateActive = false,
  onOpenAllSources,
  visible,
  interfaceMode,
  collections,
  collectionsVisible,
  activeCollectionId,
  collectionsLoading,
  collectionsError,
  busyCollectionId,
  selectedLocationCount,
  favoritesVisible,
  rootId,
  rootPath,
  recentLibraries,
  recentLibrariesLoading,
  recentLibrariesError,
  switchingRootId,
  filter,
  filteredTotal,
  catalogTotal,
  filterLoading,
  filterError,
  filterDisabled,
  openDisabled,
  setFilter,
  sort,
  setSort,
  folders,
  folderPrefix,
  onSelectFolder,
  onSelectCollection,
  onCreateCollection,
  onAddSelectionToCollection,
  onRemoveSelectionFromCollection,
  onDeleteCollection,
  onOpenFolder,
  onSwitchLibrary,
  scanScope,
  sourceManagement,
}: LibrarySidebarProps) {
  const [creatingCollection, setCreatingCollection] = useState(false);
  const [collectionName, setCollectionName] = useState('');
  const [deleteConfirmationId, setDeleteConfirmationId] = useState<string | null>(null);
  const collectionNameInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!creatingCollection) return undefined;
    const frame = window.requestAnimationFrame(() => collectionNameInputRef.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, [creatingCollection]);

  const submitCollection = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!collectionName.trim()) return;
    if (await onCreateCollection(collectionName)) {
      setCollectionName('');
      setCreatingCollection(false);
    }
  };

  const completeCollectionDeletion = async (collectionId: string) => {
    const deleted = await onDeleteCollection(collectionId);
    if (deleted) setDeleteConfirmationId(null);
  };

  const confirmCollectionDeletion = () => {
    if (activeCollectionId) void completeCollectionDeletion(activeCollectionId);
  };

  return (
    <aside
      data-testid="atlas-sidebar"
      {...stylex.props(
        styles.root,
        interfaceMode === 'spatial' && styles.spatialRoot,
        !visible && styles.hidden,
      )}
      aria-hidden={!visible}
      inert={!visible}
    >
      <LibrarySources
        aggregateActive={aggregateActive}
        {...(onOpenAllSources ? { onOpenAllSources } : {})}
        interfaceMode={interfaceMode}
        rootId={rootId}
        rootPath={rootPath}
        catalogTotal={catalogTotal}
        recentLibraries={recentLibraries}
        recentLibrariesLoading={recentLibrariesLoading}
        recentLibrariesError={recentLibrariesError}
        switchingRootId={switchingRootId}
        openDisabled={openDisabled}
        onOpenFolder={onOpenFolder}
        onSwitchLibrary={onSwitchLibrary}
        scanScope={scanScope}
        sourceManagement={sourceManagement}
      />
      {boardDocuments}
      <LibraryFolders
        folders={folders}
        folderPrefix={folderPrefix}
        catalogTotal={catalogTotal}
        disabled={filterDisabled}
        onSelectFolder={onSelectFolder}
      />
      {collectionsVisible ? (
        <section {...stylex.props(styles.section, interfaceMode === 'spatial' && styles.spatialSection)}>
          <p {...stylex.props(styles.sectionLabel)}>Collections</p>
          <div {...stylex.props(styles.navList)}>
            <button
              type="button"
              data-testid="collection-all-images"
              aria-current={activeCollectionId === null ? 'page' : undefined}
              {...stylex.props(styles.navItem, activeCollectionId === null && styles.activeItem)}
              disabled={busyCollectionId !== null}
              onClick={() => onSelectCollection(null)}
            >
              <Images size={14} strokeWidth={1.7} aria-hidden="true" />
              <span {...stylex.props(styles.sourcePath)}>Toutes les images</span>
              <span {...stylex.props(styles.count)}>
                {rootId || aggregateActive ? catalogTotal.toLocaleString('fr-FR') : '—'}
              </span>
            </button>
            {collections.map((collection) => {
              const active = activeCollectionId === collection.collectionId;
              const busy = busyCollectionId === collection.collectionId;
              return (
                <div key={collection.collectionId} {...stylex.props(styles.collectionRow)}>
                  <button
                    type="button"
                    data-testid={`collection-${collection.collectionId}`}
                    aria-current={active ? 'page' : undefined}
                    aria-busy={busy}
                    {...stylex.props(styles.navItem, active && styles.activeItem)}
                    disabled={busyCollectionId !== null}
                    onClick={() => onSelectCollection(collection.collectionId)}
                  >
                    <Folder size={14} strokeWidth={1.7} aria-hidden="true" />
                    <span {...stylex.props(styles.sourcePath)}>{collection.name}</span>
                    <span {...stylex.props(styles.count)}>
                      {collection.assetCount.toLocaleString('fr-FR')}
                    </span>
                  </button>
                  <button
                    type="button"
                    data-testid={`collection-membership-${collection.collectionId}`}
                    aria-label={`${active ? 'Retirer' : 'Ajouter'} ${selectedLocationCount.toLocaleString('fr-FR')} image${selectedLocationCount > 1 ? 's' : ''} ${active ? 'de' : 'à'} ${collection.name}`}
                    title={active ? 'Retirer la sélection' : 'Ajouter la sélection'}
                    {...stylex.props(styles.collectionAction)}
                    disabled={selectedLocationCount === 0 || busyCollectionId !== null}
                    onClick={() =>
                      void (active
                        ? onRemoveSelectionFromCollection(collection.collectionId)
                        : onAddSelectionToCollection(collection.collectionId))
                    }
                  >
                    {active ? (
                      <Minus size={13} strokeWidth={1.8} aria-hidden="true" />
                    ) : (
                      <Plus size={13} strokeWidth={1.8} aria-hidden="true" />
                    )}
                  </button>
                </div>
              );
            })}
          </div>
          {collectionsLoading ? (
            <output {...stylex.props(styles.sourceStatus)}>Actualisation des collections…</output>
          ) : null}
          {collectionsError ? (
            <p role="alert" {...stylex.props(styles.sourceStatus, styles.sourceError)}>
              Collections indisponibles
            </p>
          ) : null}
          {creatingCollection ? (
            <form {...stylex.props(styles.createForm)} onSubmit={(event) => void submitCollection(event)}>
              <input
                data-testid="collection-name-input"
                aria-label="Nom de la nouvelle collection"
                maxLength={80}
                ref={collectionNameInputRef}
                value={collectionName}
                {...stylex.props(styles.createInput)}
                onChange={(event) => setCollectionName(event.currentTarget.value)}
              />
              <button
                type="submit"
                aria-label="Créer la collection"
                title="Créer"
                {...stylex.props(styles.collectionAction)}
                disabled={!collectionName.trim() || busyCollectionId !== null}
              >
                <Plus size={13} strokeWidth={1.8} aria-hidden="true" />
              </button>
              <button
                type="button"
                aria-label="Annuler la création"
                title="Annuler"
                {...stylex.props(styles.collectionAction)}
                onClick={() => {
                  setCollectionName('');
                  setCreatingCollection(false);
                }}
              >
                <X size={13} strokeWidth={1.8} aria-hidden="true" />
              </button>
            </form>
          ) : (
            <div {...stylex.props(styles.collectionFooter)}>
              <button
                type="button"
                data-testid="collection-create"
                {...stylex.props(styles.textAction)}
                disabled={!rootId || busyCollectionId !== null}
                onClick={() => setCreatingCollection(true)}
              >
                <Plus size={12} strokeWidth={1.8} aria-hidden="true" />
                Nouvelle
              </button>
              {activeCollectionId ? (
                deleteConfirmationId === activeCollectionId ? (
                  <>
                    <button
                      type="button"
                      data-testid="collection-delete-confirm"
                      {...stylex.props(styles.textAction, styles.dangerAction)}
                      disabled={busyCollectionId !== null}
                      onClick={confirmCollectionDeletion}
                    >
                      Confirmer
                    </button>
                    <button
                      type="button"
                      {...stylex.props(styles.textAction)}
                      onClick={() => setDeleteConfirmationId(null)}
                    >
                      Annuler
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    data-testid="collection-delete"
                    {...stylex.props(styles.textAction, styles.dangerAction)}
                    disabled={busyCollectionId !== null}
                    onClick={() => setDeleteConfirmationId(activeCollectionId)}
                  >
                    <Trash2 size={12} strokeWidth={1.7} aria-hidden="true" />
                    Supprimer
                  </button>
                )
              ) : null}
            </div>
          )}
        </section>
      ) : null}
      <BrowseFilters
        favoritesVisible={favoritesVisible}
        filter={filter}
        total={filteredTotal}
        catalogTotal={catalogTotal}
        loading={filterLoading}
        error={filterError}
        disabled={filterDisabled}
        setFilter={setFilter}
        sort={sort}
        setSort={setSort}
      />
    </aside>
  );
}
