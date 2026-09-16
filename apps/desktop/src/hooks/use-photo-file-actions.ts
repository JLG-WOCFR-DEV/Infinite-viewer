import type { BrowseAsset } from '@infinite-viewer/contracts';
import { useCallback } from 'react';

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
  { onEmptyPhoto }: { readonly onEmptyPhoto?: () => void } = {},
) {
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
    try {
      const result = await moveSelectionToTrash(payload);
      if (!result.trashed) return;
      removeResidentLocation(selectedAsset.locationKey);
      if (useLibraryStore.getState().selectedLocationKey === null) onEmptyPhoto?.();
    } catch (error: unknown) {
      console.error('Move to trash failed', error);
    }
  }, [onEmptyPhoto, removeResidentLocation, selectedAsset]);

  const onUndoTrash = useCallback(async () => {
    try {
      const result = await undoLastTrash();
      if (result.restored) invalidateBrowse();
    } catch (error: unknown) {
      console.error('Undo trash failed', error);
    }
  }, [invalidateBrowse]);

  return {
    onToggleNativeFullscreen,
    onRevealInFileManager,
    onCopySelectionPath,
    onOpenDefault,
    onOpenWith,
    onMoveToTrash,
    onUndoTrash,
  };
}
