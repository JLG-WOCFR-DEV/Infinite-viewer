import type { BrowseClassificationFilter } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { FolderOpen, Images } from 'lucide-react';
import type { Dispatch, SetStateAction } from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';
import { BrowseFilters } from './browse-filters';

interface LibrarySidebarProps {
  readonly visible: boolean;
  readonly interfaceMode: InterfaceMode;
  readonly collections: ReadonlyArray<readonly [label: string, count: string]>;
  readonly rootPath: string | null;
  readonly filter: BrowseClassificationFilter;
  readonly filteredTotal: number;
  readonly catalogTotal: number;
  readonly filterLoading: boolean;
  readonly filterError: string | null;
  readonly filterDisabled: boolean;
  readonly openDisabled: boolean;
  readonly setFilter: Dispatch<SetStateAction<BrowseClassificationFilter>>;
  readonly onOpenFolder: () => void;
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
    fontSize: 10,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  navList: {
    display: 'grid',
    gap: 2,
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
    fontSize: 12,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surface,
      color: viewerTokens.text,
    },
  },
  activeItem: {
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    fontWeight: 650,
  },
  staticItem: {
    cursor: 'default',
  },
  count: {
    marginLeft: 'auto',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: 10,
  },
  sourcePath: {
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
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
  rootPath,
  filter,
  filteredTotal,
  catalogTotal,
  filterLoading,
  filterError,
  filterDisabled,
  openDisabled,
  setFilter,
  onOpenFolder,
}: LibrarySidebarProps) {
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
      <section {...stylex.props(styles.section, interfaceMode === 'spatial' && styles.spatialSection)}>
        <p {...stylex.props(styles.sectionLabel)}>Bibliothèque</p>
        <div {...stylex.props(styles.navList)}>
          {collections.map(([label, count]) => (
            <div
              key={label}
              aria-current="page"
              {...stylex.props(styles.navItem, styles.activeItem, styles.staticItem)}
            >
              {interfaceMode === 'spatial' ? <Images size={14} strokeWidth={1.7} aria-hidden="true" /> : null}
              {label}
              <span {...stylex.props(styles.count)}>{count}</span>
            </div>
          ))}
        </div>
      </section>
      <BrowseFilters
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
        <div {...stylex.props(styles.navList)}>
          {rootPath ? (
            <div {...stylex.props(styles.navItem, styles.staticItem)} title={rootPath}>
              <span {...stylex.props(styles.sourcePath)}>{displayRootName(rootPath)}</span>
              <span {...stylex.props(styles.count)}>LOCAL</span>
            </div>
          ) : (
            <button
              type="button"
              {...stylex.props(styles.navItem)}
              disabled={openDisabled}
              onClick={onOpenFolder}
            >
              <FolderOpen size={14} /> Ajouter un dossier
            </button>
          )}
        </div>
      </section>
    </aside>
  );
}
