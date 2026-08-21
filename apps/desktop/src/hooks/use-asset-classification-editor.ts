import type { AssetClassification, BrowseAsset } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useState } from 'react';

import { updateAssetClassifications } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';

export type AssetClassificationChanges = Partial<Omit<AssetClassification, 'assetId'>>;

export function createAssetClassificationUpdates(
  assets: ReadonlyArray<BrowseAsset>,
  changes: AssetClassificationChanges,
): ReadonlyArray<AssetClassification> {
  return assets.map((asset) => ({
    assetId: asset.assetId,
    rating: changes.rating ?? asset.rating,
    favorite: changes.favorite ?? asset.favorite,
    label: changes.label === undefined ? asset.label : changes.label,
  }));
}

export interface UseAssetClassificationEditorOptions {
  readonly selectedLocationKey: string | null;
  readonly selectedContentAssets: ReadonlyArray<BrowseAsset>;
}

export interface AssetClassificationEditor {
  readonly saving: boolean;
  readonly error: string | null;
  readonly change: (changes: AssetClassificationChanges) => Promise<void>;
}

export function useAssetClassificationEditor({
  selectedLocationKey,
  selectedContentAssets,
}: UseAssetClassificationEditorOptions): AssetClassificationEditor {
  const updateClassifications = useLibraryStore((state) => state.updateClassifications);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setError(null), [selectedLocationKey]);

  const change = useCallback(
    async (changes: AssetClassificationChanges) => {
      if (selectedContentAssets.length === 0 || saving) return;
      const payloads = createAssetClassificationUpdates(selectedContentAssets, changes);
      setSaving(true);
      setError(null);
      try {
        const persisted = await updateAssetClassifications({ assets: payloads });
        updateClassifications(persisted.assets);
      } catch (cause: unknown) {
        setError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        setSaving(false);
      }
    },
    [saving, selectedContentAssets, updateClassifications],
  );

  return { saving, error, change };
}
