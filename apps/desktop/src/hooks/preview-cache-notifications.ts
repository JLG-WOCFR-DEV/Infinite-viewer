import type { PreviewCacheNotification } from '@infinite-viewer/contracts';

import { acceptedPreviewRelativePath } from '../photo-filmstrip-model';
import { useLibraryStore } from '../stores/use-library-store';

export function applyPreviewCacheNotification(notification: PreviewCacheNotification): void {
  const state = useLibraryStore.getState();
  const asset = state.assets.find((candidate) => candidate.locationKey === notification.locationKey);
  if (
    !asset ||
    asset.assetId !== notification.assetId ||
    asset.geometryRevision !== notification.geometryRevision ||
    !acceptedPreviewRelativePath(notification.cachePath) ||
    asset.previewCachePath === notification.cachePath
  )
    return;
  state.markPreviewCached(asset.locationKey, notification.cachePath);
}
