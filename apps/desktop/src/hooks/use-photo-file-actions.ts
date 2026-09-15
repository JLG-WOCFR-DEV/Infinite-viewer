import type { BrowseAsset } from '@infinite-viewer/contracts';
import { useCallback } from 'react';

import {
  copySelectionPath,
  photoSelectionPayload,
  revealInFileManager,
  toggleNativeFullscreen,
} from '../services/photo-service';
import { useUiStore } from '../stores/use-ui-store';

export function usePhotoFileActions(selectedAsset: BrowseAsset | null) {
  const setNativeFullscreen = useUiStore((state) => state.setNativeFullscreen);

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

  return {
    onToggleNativeFullscreen,
    onRevealInFileManager,
    onCopySelectionPath,
  };
}
