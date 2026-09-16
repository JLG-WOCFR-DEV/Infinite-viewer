import type { BrowseFolder } from '@infinite-viewer/contracts';
import * as stylex from '@stylexjs/stylex';
import { Folder, FolderTree } from 'lucide-react';

import { librarySidebarStyles as styles } from './library-sidebar.stylex';

interface LibraryFoldersProps {
  readonly folders: ReadonlyArray<BrowseFolder>;
  readonly folderPrefix: string | null;
  readonly catalogTotal: number;
  readonly disabled: boolean;
  readonly onSelectFolder: (prefix: string | null) => void;
}

export function LibraryFolders({
  folders,
  folderPrefix,
  catalogTotal,
  disabled,
  onSelectFolder,
}: LibraryFoldersProps) {
  if (folders.length === 0) return null;

  return (
    <section {...stylex.props(styles.section)}>
      <p {...stylex.props(styles.sectionLabel)}>Dossiers</p>
      <div {...stylex.props(styles.navList)}>
        <button
          type="button"
          data-testid="browse-folder-all"
          aria-current={folderPrefix === null ? 'page' : undefined}
          {...stylex.props(styles.navItem, folderPrefix === null && styles.activeItem)}
          disabled={disabled}
          onClick={() => onSelectFolder(null)}
        >
          <FolderTree size={14} strokeWidth={1.7} aria-hidden="true" />
          <span {...stylex.props(styles.sourcePath)}>Tous les dossiers</span>
          <span {...stylex.props(styles.count)}>{catalogTotal.toLocaleString('fr-FR')}</span>
        </button>
        {folders.map((folder) => {
          const active = folderPrefix === folder.prefix;
          return (
            <button
              key={folder.prefix}
              type="button"
              data-testid="browse-folder-item"
              data-folder-prefix={folder.prefix}
              aria-current={active ? 'page' : undefined}
              {...stylex.props(styles.navItem, active && styles.activeItem)}
              style={{ paddingInlineStart: 8 + folder.depth * 14 }}
              disabled={disabled}
              onClick={() => onSelectFolder(folder.prefix)}
            >
              <Folder size={14} strokeWidth={1.7} aria-hidden="true" />
              <span {...stylex.props(styles.sourcePath)}>{folder.name}</span>
              <span {...stylex.props(styles.count)}>{folder.assetCount.toLocaleString('fr-FR')}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
