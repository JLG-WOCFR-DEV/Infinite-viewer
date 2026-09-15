import type { BrowseAsset, PhotoInspectInfo } from '@infinite-viewer/contracts';
import { useEffect, useState } from 'react';

import { inspectSelection, photoSelectionPayload } from '../services/photo-service';

export function usePhotoInspectInfo(asset: BrowseAsset | null, enabled: boolean): PhotoInspectInfo | null {
  const requestKey = enabled && asset ? `${asset.assetId}:${asset.locationKey}` : null;
  const [cached, setCached] = useState<{
    readonly key: string;
    readonly info: PhotoInspectInfo;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    if (requestKey !== null && asset) {
      const payload = photoSelectionPayload(asset);
      if (payload) {
        void inspectSelection(payload)
          .then((info) => {
            if (!cancelled) setCached({ key: requestKey, info });
          })
          .catch((error: unknown) => {
            console.error('Photo inspect info failed', error);
          });
      }
    }
    return () => {
      cancelled = true;
    };
  }, [asset, requestKey]);

  return cached?.key === requestKey ? cached.info : null;
}
