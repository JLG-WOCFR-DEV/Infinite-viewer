import { describe, expect, it, vi } from 'vitest';

import {
  folderDropRejectionMessage,
  selectLibraryFolder,
  type LibraryFolderSelectionAttempt,
} from './use-library-folder-intake';

function createAttempt(
  overrides: Partial<LibraryFolderSelectionAttempt> = {},
): LibraryFolderSelectionAttempt {
  return {
    rootAvailable: false,
    isBlocked: () => false,
    selectFolder: async () => 'folder-grant',
    ingestFolderGrant: vi.fn<LibraryFolderSelectionAttempt['ingestFolderGrant']>(),
    setLibraryStatus: vi.fn<LibraryFolderSelectionAttempt['setLibraryStatus']>(),
    setLibraryError: vi.fn<LibraryFolderSelectionAttempt['setLibraryError']>(),
    ...overrides,
  };
}

describe('selectLibraryFolder', () => {
  it('selects then forwards an opaque folder grant to the scan owner', async () => {
    const attempt = createAttempt();

    await selectLibraryFolder(attempt);

    expect(attempt.setLibraryStatus).toHaveBeenCalledWith('selecting');
    expect(attempt.ingestFolderGrant).toHaveBeenCalledWith('folder-grant');
    expect(attempt.setLibraryError).not.toHaveBeenCalled();
  });

  it('restores the existing library status when selection is cancelled', async () => {
    const attempt = createAttempt({ rootAvailable: true, selectFolder: async () => null });

    await selectLibraryFolder(attempt);

    expect(attempt.setLibraryStatus).toHaveBeenNthCalledWith(1, 'selecting');
    expect(attempt.setLibraryStatus).toHaveBeenNthCalledWith(2, 'ready');
    expect(attempt.ingestFolderGrant).not.toHaveBeenCalled();
  });

  it('reports picker failures without starting a scan', async () => {
    const attempt = createAttempt({
      selectFolder: async () => {
        throw new Error('picker unavailable');
      },
    });

    await selectLibraryFolder(attempt);

    expect(attempt.setLibraryError).toHaveBeenCalledWith('picker unavailable');
    expect(attempt.ingestFolderGrant).not.toHaveBeenCalled();
  });

  it('does not open a picker while rename owns the library', async () => {
    const selectFolder = vi.fn<LibraryFolderSelectionAttempt['selectFolder']>();
    const attempt = createAttempt({ isBlocked: () => true, selectFolder });

    await selectLibraryFolder(attempt);

    expect(selectFolder).not.toHaveBeenCalled();
    expect(attempt.setLibraryStatus).not.toHaveBeenCalled();
  });
});

describe('folderDropRejectionMessage', () => {
  it('keeps the native single-folder and non-folder rejection messages distinct', () => {
    expect(folderDropRejectionMessage('singleFolderRequired')).toBe('Déposez un seul dossier à la fois.');
    expect(folderDropRejectionMessage('folderRequired')).toBe('Déposez un dossier, pas des fichiers isolés.');
    expect(folderDropRejectionMessage('mixedDropPartial')).toBe(
      'Dépôt mixte : l’image a été ouverte, le dossier n’a pas été ajouté.',
    );
  });
});
