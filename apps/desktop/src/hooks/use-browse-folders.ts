import type { BrowseFolder } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useState } from 'react';

import { parseBrowseFolderPrefix } from '../browse-folder-model';
import { listBrowseFolders } from '../services/library-service';
import type { LibraryStatus } from '../stores/use-library-store';

const EMPTY_FOLDERS: ReadonlyArray<BrowseFolder> = [];

interface UseBrowseFoldersOptions {
  readonly rootId: string | null;
  readonly libraryStatus: LibraryStatus;
  readonly catalogRevision: number;
  readonly collectionId: string | null;
}

export interface BrowseFoldersState {
  readonly folders: ReadonlyArray<BrowseFolder>;
  readonly folderPrefix: string | null;
  readonly select: (prefix: string | null) => void;
}

export function useBrowseFolders({
  rootId,
  libraryStatus,
  catalogRevision,
  collectionId,
}: UseBrowseFoldersOptions): BrowseFoldersState {
  const [loaded, setLoaded] = useState<{
    readonly rootId: string;
    readonly loadKey: string;
    readonly folders: ReadonlyArray<BrowseFolder>;
  } | null>(null);
  const [selection, setSelection] = useState<{
    readonly rootId: string | null;
    readonly prefix: string | null;
  }>({ rootId, prefix: null });

  if (selection.rootId !== rootId) {
    setSelection({ rootId, prefix: null });
  }
  if (loaded !== null && loaded.rootId !== rootId) {
    setLoaded(null);
  }

  const loadKey =
    rootId && libraryStatus === 'ready' ? `${rootId}:${collectionId ?? ''}:${catalogRevision}` : null;
  const folders = loaded?.rootId === rootId ? loaded.folders : EMPTY_FOLDERS;
  const folderPrefix = selection.rootId === rootId ? selection.prefix : null;

  useEffect(() => {
    if (!rootId || !loadKey) return undefined;
    let cancelled = false;
    void listBrowseFolders(rootId, collectionId)
      .then((nextFolders) => {
        if (cancelled) return;
        setLoaded({ rootId, loadKey, folders: nextFolders });
        setSelection((current) =>
          current.rootId === rootId &&
          current.prefix !== null &&
          !nextFolders.some((folder) => folder.prefix === current.prefix)
            ? { rootId, prefix: null }
            : current,
        );
      })
      .catch(() => {
        if (!cancelled) setLoaded({ rootId, loadKey, folders: EMPTY_FOLDERS });
      });
    return () => {
      cancelled = true;
    };
  }, [collectionId, loadKey, rootId]);

  const select = useCallback((prefix: string | null) => {
    setSelection((current) => ({
      rootId: current.rootId,
      prefix: prefix ? parseBrowseFolderPrefix(prefix) : null,
    }));
  }, []);

  return { folders, folderPrefix, select };
}
