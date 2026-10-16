import type { BrowseAsset } from '@infinite-viewer/contracts';
import { useCallback, useRef, useState } from 'react';
import type { SourceQueryWorkspace } from '../source-query-workspace';

import {
  copySelectionPath,
  moveSelectionToTrash,
  openSelectionDefault,
  openSelectionWith,
  photoSelectionPayload,
  revealInFileManager,
  toggleNativeFullscreen,
  undoLastTrash,
} from '../services/photo-service';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';

export function usePhotoFileActions(
  selectedAsset: BrowseAsset | null,
  {
    onEmptyPhoto,
    sourceQuery,
  }: {
    readonly onEmptyPhoto?: () => void;
    readonly sourceQuery?: Pick<SourceQueryWorkspace, 'beginFileAction' | 'getFileActionScopeKey'> | null;
  } = {},
) {
  const rootId = useLibraryStore((state) => state.rootId);
  const busy = useRef(false);
  const [pending, setPending] = useState(false);
  const scope = sourceQuery?.getFileActionScopeKey() ?? `root:${selectedAsset?.rootId ?? rootId ?? 'idle'}`;
  const [failure, setFailure] = useState<{ readonly scope: string; readonly message: string } | null>(null);
  const setNativeFullscreen = useUiStore((state) => state.setNativeFullscreen);
  const removeResidentLocation = useLibraryStore((state) => state.removeResidentLocation);
  const invalidateBrowse = useLibraryStore((state) => state.invalidateBrowse);

  const onToggleNativeFullscreen = useCallback(async () => {
    try {
      const next = await toggleNativeFullscreen();
      setNativeFullscreen(next.fullscreen);
    } catch (error: unknown) {
      console.error('Native fullscreen failed', error);
    }
  }, [setNativeFullscreen]);

  const onRevealInFileManager = useCallback(async () => {
    const payload = photoSelectionPayload(selectedAsset);
    if (!payload) return;
    try {
      await revealInFileManager(payload);
    } catch (error: unknown) {
      console.error('Reveal in file manager failed', error);
    }
  }, [selectedAsset]);

  const onCopySelectionPath = useCallback(async () => {
    const payload = photoSelectionPayload(selectedAsset);
    if (!payload) return;
    try {
      await copySelectionPath(payload);
    } catch (error: unknown) {
      console.error('Copy file path failed', error);
    }
  }, [selectedAsset]);

  const onOpenDefault = useCallback(async () => {
    const payload = photoSelectionPayload(selectedAsset);
    if (!payload) return;
    try {
      await openSelectionDefault(payload);
    } catch (error: unknown) {
      console.error('Open with default app failed', error);
    }
  }, [selectedAsset]);

  const onOpenWith = useCallback(async () => {
    const payload = photoSelectionPayload(selectedAsset);
    if (!payload) return;
    try {
      await openSelectionWith(payload);
    } catch (error: unknown) {
      console.error('Open with picker failed', error);
    }
  }, [selectedAsset]);

  const onMoveToTrash = useCallback(async () => {
    const payload = photoSelectionPayload(selectedAsset);
    if (!payload || !selectedAsset) return;
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    const complete = sourceQuery?.beginFileAction();
    setFailure(null);
    let succeeded = false;
    try {
      const result = await moveSelectionToTrash(payload);
      if (!result.trashed) return;
      succeeded = true;
      if (complete) {
        if ((await complete(useUiStore.getState().layoutMode === 'focus')) === 'empty') onEmptyPhoto?.();
        return;
      }
      if (useLibraryStore.getState().rootId !== selectedAsset.rootId) return;
      removeResidentLocation(selectedAsset.locationKey);
      if (useLibraryStore.getState().selectedLocationKey === null) onEmptyPhoto?.();
    } catch (error: unknown) {
      setFailure({
        scope,
        message: succeeded
          ? 'Le fichier est à la corbeille, mais la vue n’a pas pu être actualisée. Réouvrez la source.'
          : 'La mise à la corbeille a échoué. Le fichier est peut-être indisponible ou protégé.',
      });
      console.warn('Move to trash failed', error);
    } finally {
      busy.current = false;
      setPending(false);
    }
  }, [onEmptyPhoto, removeResidentLocation, scope, selectedAsset, sourceQuery]);

  const onUndoTrash = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    const complete = sourceQuery?.beginFileAction();
    const root = useLibraryStore.getState().rootId;
    setFailure(null);
    let succeeded = false;
    try {
      const result = await undoLastTrash();
      if (!result.restored) return;
      succeeded = true;
      if (complete) {
        if ((await complete(useUiStore.getState().layoutMode === 'focus')) === 'empty') onEmptyPhoto?.();
      } else if (useLibraryStore.getState().rootId === root) invalidateBrowse();
    } catch (error: unknown) {
      setFailure({
        scope,
        message: succeeded
          ? 'Le fichier est restauré, mais la vue n’a pas pu être actualisée. Réouvrez la source.'
          : 'La restauration a échoué. Vérifiez que le dossier est accessible et que le nom est libre, puis réessayez.',
      });
      console.warn('Undo trash failed', error);
    } finally {
      busy.current = false;
      setPending(false);
    }
  }, [invalidateBrowse, onEmptyPhoto, scope, sourceQuery]);

  return {
    pending,
    error: failure?.scope === scope ? failure.message : null,
    onToggleNativeFullscreen,
    onRevealInFileManager,
    onCopySelectionPath,
    onOpenDefault,
    onOpenWith,
    onMoveToTrash,
    onUndoTrash,
  };
}
