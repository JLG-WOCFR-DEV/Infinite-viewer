import { LIBRARY_EVENTS } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useState } from 'react';

import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';

export interface LibraryFolderSelectionAttempt {
  readonly rootAvailable: boolean;
  readonly isBlocked: () => boolean;
  readonly selectFolder: () => Promise<string | null>;
  readonly ingestFolderGrant: (folderGrantId: string) => Promise<void>;
  readonly setLibraryStatus: (status: LibraryStatus) => void;
  readonly setLibraryError: (message: string) => void;
}

export async function selectLibraryFolder({
  rootAvailable,
  isBlocked,
  selectFolder,
  ingestFolderGrant,
  setLibraryStatus,
  setLibraryError,
}: LibraryFolderSelectionAttempt): Promise<void> {
  if (isBlocked()) return;

  setLibraryStatus('selecting');
  try {
    const folderGrantId = await selectFolder();
    if (!folderGrantId) {
      setLibraryStatus(rootAvailable ? 'ready' : 'idle');
      return;
    }
    await ingestFolderGrant(folderGrantId);
  } catch (error: unknown) {
    setLibraryError(error instanceof Error ? error.message : String(error));
  }
}

export function folderDropRejectionMessage(code: string): string {
  switch (code) {
    case 'singleFolderRequired':
      return 'Déposez un seul dossier à la fois.';
    case 'mixedDropPartial':
      return 'Dépôt mixte : l’image a été ouverte, le dossier n’a pas été ajouté.';
    case 'folderBatchRejected':
      return 'Ces dossiers ne peuvent pas être ajoutés ensemble. Vérifiez leur accès, les doublons et la limite de 24 sources.';
    case 'imageOpenFailed':
      return 'Cette image ne peut pas être ouverte.';
    default:
      return 'Déposez un dossier, pas des fichiers isolés.';
  }
}

export interface UseLibraryFolderIntakeOptions {
  readonly rootAvailable: boolean;
  readonly isBlocked: () => boolean;
  readonly chooseFolder: () => Promise<string | null>;
  readonly openSamples: () => Promise<string | null>;
  readonly ingestFolderGrant: (folderGrantId: string) => Promise<void>;
}

export interface LibraryFolderIntake {
  readonly dropHover: boolean;
  readonly openFolder: () => Promise<void>;
  readonly openSamples: () => Promise<void>;
}

export function useLibraryFolderIntake({
  rootAvailable,
  isBlocked,
  chooseFolder,
  openSamples,
  ingestFolderGrant,
}: UseLibraryFolderIntakeOptions): LibraryFolderIntake {
  const setLibraryStatus = useLibraryStore((state) => state.setStatus);
  const setLibraryError = useLibraryStore((state) => state.setError);
  const [dropHover, setDropHover] = useState(false);

  const runSelection = useCallback(
    (selectFolder: () => Promise<string | null>) =>
      selectLibraryFolder({
        rootAvailable,
        isBlocked,
        selectFolder,
        ingestFolderGrant,
        setLibraryStatus,
        setLibraryError,
      }),
    [ingestFolderGrant, isBlocked, rootAvailable, setLibraryError, setLibraryStatus],
  );
  const openFolder = useCallback(() => runSelection(chooseFolder), [chooseFolder, runSelection]);
  const openSampleFolder = useCallback(() => runSelection(openSamples), [openSamples, runSelection]);

  useEffect(() => {
    if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) return undefined;
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    void import('@tauri-apps/api/event').then(({ listen }) => {
      if (disposed) return;
      void listen<string>(LIBRARY_EVENTS.folderGranted, (event) => {
        void ingestFolderGrant(event.payload);
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
      void listen<string>(LIBRARY_EVENTS.folderRejected, (event) => {
        recordDiagnostic('warn', 'library', folderDropRejectionMessage(event.payload));
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
      void listen<boolean>(LIBRARY_EVENTS.dropHover, (event) => {
        setDropHover(event.payload);
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
    });
    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [ingestFolderGrant]);

  return { dropHover, openFolder, openSamples: openSampleFolder };
}
