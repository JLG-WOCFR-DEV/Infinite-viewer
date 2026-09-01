import type {
  BrowseClassificationFilter,
  ManualCollectionSummary,
  RecentLibrarySummary,
} from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Folder, FolderPlus, Images, Minus, Plus, Trash2, X } from 'lucide-react';
import { useEffect, useRef, useState, type Dispatch, type FormEvent, type SetStateAction } from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';
import { BrowseFilters } from './browse-filters';

interface LibrarySidebarProps {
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
  readonly onSelectCollection: (collectionId: string | null) => void;
  readonly onCreateCollection: (name: string) => Promise<boolean>;
  readonly onAddSelectionToCollection: (collectionId: string) => Promise<boolean>;
  readonly onRemoveSelectionFromCollection: (collectionId: string) => Promise<boolean>;
  readonly onDeleteCollection: (collectionId: string) => Promise<boolean>;
  readonly onOpenFolder: () => void;
  readonly onSwitchLibrary: (rootId: string) => void;
}

const styles = stylex.create({
  root: {
    minWidth: 0,
    minHeight: 0,
    overflow: 'hidden',
    borderRight: 0,
    backgroundColor: 'transparent',
    transition: 'opacity 120ms ease',
  },
  hidden: {
    opacity: 0,
    pointerEvents: 'none',
  },
  spatialRoot: {
    backgroundColor: viewerTokens.chrome,
  },
  section: {
    padding: '13px 12px 8px',
  },
  spatialSection: {
    padding: '10px 8px 6px',
  },
  sectionLabel: {
    margin: '0 0 8px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  navList: {
    display: 'grid',
    gap: 2,
  },
  collectionRow: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 28px',
    gap: 2,
  },
  collectionAction: {
    width: 28,
    height: 30,
    display: 'grid',
    placeItems: 'center',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: -2,
    },
    ':disabled': {
      cursor: 'default',
      opacity: 0.38,
    },
  },
  navItem: {
    height: 30,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    textAlign: 'left',
    cursor: 'pointer',
    ':disabled': {
      cursor: 'default',
      opacity: 0.58,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: -2,
    },
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
  },
  activeItem: {
    backgroundColor: viewerTokens.surfaceSelected,
    color: viewerTokens.text,
    fontWeight: 650,
  },
  count: {
    marginLeft: 'auto',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    fontVariantNumeric: 'tabular-nums',
  },
  activeMarker: {
    width: 5,
    height: 5,
    flex: '0 0 auto',
    borderRadius: 999,
    backgroundColor: viewerTokens.accent,
  },
  sourceIcon: {
    flex: '0 0 auto',
  },
  sourcePath: {
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  sourceStatus: {
    display: 'block',
    margin: '6px 8px 4px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.35,
  },
  sourceError: {
    color: viewerTokens.danger,
  },
  collectionFooter: {
    display: 'flex',
    alignItems: 'center',
    gap: 4,
    marginTop: 7,
  },
  textAction: {
    minHeight: 26,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 5,
    padding: '0 7px',
    border: 0,
    borderRadius: 5,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      cursor: 'default',
      opacity: 0.45,
    },
  },
  dangerAction: {
    color: viewerTokens.danger,
  },
  createForm: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 28px 28px',
    gap: 3,
    marginTop: 7,
  },
  createInput: {
    minWidth: 0,
    height: 28,
    padding: '0 7px',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: 5,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeLabel,
    outline: 'none',
    ':focus': {
      borderColor: viewerTokens.focus,
      boxShadow: `0 0 0 1px ${viewerTokens.focus}`,
    },
  },
});

function displayRootName(rootPath: string): string {
  const segments = rootPath.split(/[\\/]/).filter(Boolean);
  return segments.at(-1) ?? rootPath;
}

export function LibrarySidebar({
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
  onSelectCollection,
  onCreateCollection,
  onAddSelectionToCollection,
  onRemoveSelectionFromCollection,
  onDeleteCollection,
  onOpenFolder,
  onSwitchLibrary,
}: LibrarySidebarProps) {
  const [creatingCollection, setCreatingCollection] = useState(false);
  const [collectionName, setCollectionName] = useState('');
  const [deleteConfirmationId, setDeleteConfirmationId] = useState<string | null>(null);
  const collectionNameInputRef = useRef<HTMLInputElement | null>(null);
  const currentSource = rootId && rootPath ? { rootId, rootPath, total: catalogTotal } : null;
  const currentSourceListed =
    currentSource !== null &&
    recentLibraries.some((library) => library.rootId.toLowerCase() === currentSource.rootId.toLowerCase());
  const sources =
    currentSource && !currentSourceListed ? [currentSource, ...recentLibraries] : recentLibraries;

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
              {interfaceMode === 'spatial' ? <Images size={14} strokeWidth={1.7} aria-hidden="true" /> : null}
              <span {...stylex.props(styles.sourcePath)}>Toutes les images</span>
              <span {...stylex.props(styles.count)}>{catalogTotal.toLocaleString('fr-FR')}</span>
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
                    {interfaceMode === 'spatial' ? (
                      <Images size={14} strokeWidth={1.7} aria-hidden="true" />
                    ) : null}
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
      />
      <section {...stylex.props(styles.section, interfaceMode === 'spatial' && styles.spatialSection)}>
        <p {...stylex.props(styles.sectionLabel)}>Sources</p>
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
                aria-label={`${active ? 'Bibliothèque active' : 'Ouvrir la bibliothèque'} ${displayRootName(library.rootPath)}, ${library.total.toLocaleString('fr-FR')} images`}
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
                  <Folder
                    size={13}
                    strokeWidth={1.7}
                    aria-hidden="true"
                    {...stylex.props(styles.sourceIcon)}
                  />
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
    </aside>
  );
}
