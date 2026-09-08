import type { AssetClassification, AssetLabel, BrowseAsset } from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useEffect, useState } from 'react';

import { readBrowseLocations, updateAssetClassifications } from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';
import {
  resolveClassificationTargets,
  type ReadClassificationLocations,
} from './resolve-classification-targets';

export type AssetClassificationChanges = Partial<Omit<AssetClassification, 'assetId'>>;

export type ClassificationIntent =
  | AssetClassificationChanges
  | { readonly toggleFavorite: true }
  | { readonly toggleLabel: AssetLabel };

export function classificationChangesForIntent(
  assets: ReadonlyArray<BrowseAsset>,
  intent: ClassificationIntent,
): AssetClassificationChanges {
  if ('toggleFavorite' in intent) {
    return { favorite: !assets.every((asset) => asset.favorite) };
  }
  if ('toggleLabel' in intent) {
    const labelled = assets.every((asset) => asset.label === intent.toggleLabel);
    return { label: labelled ? null : intent.toggleLabel };
  }
  return intent;
}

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
  readonly rootId: string | null;
  readonly selectedLocationKey: string | null;
  readonly selectedLocationKeys: ReadonlyArray<string>;
  readonly residentAssets: ReadonlyArray<BrowseAsset>;
  readonly readLocations?: ReadClassificationLocations;
}

export interface AssetClassificationEditor {
  readonly saving: boolean;
  readonly error: string | null;
  readonly change: (intent: ClassificationIntent) => Promise<void>;
}

function defaultReadLocations(rootId: string, locationKeys: ReadonlyArray<string>) {
  return Effect.runPromise(readBrowseLocations(rootId, locationKeys));
}

export function useAssetClassificationEditor({
  rootId,
  selectedLocationKey,
  selectedLocationKeys,
  residentAssets,
  readLocations = defaultReadLocations,
}: UseAssetClassificationEditorOptions): AssetClassificationEditor {
  const updateClassifications = useLibraryStore((state) => state.updateClassifications);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setError(null), [selectedLocationKey]);

  const change = useCallback(
    async (intent: ClassificationIntent) => {
      if (selectedLocationKeys.length === 0 || saving) return;
      setSaving(true);
      setError(null);
      try {
        const targets = await resolveClassificationTargets(
          { rootId, selectedLocationKeys, residentAssets },
          readLocations,
        );
        if (targets.length === 0) return;
        const payloads = createAssetClassificationUpdates(
          targets,
          classificationChangesForIntent(targets, intent),
        );
        const persisted = await updateAssetClassifications({ assets: payloads });
        updateClassifications(persisted.assets);
      } catch (cause: unknown) {
        setError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        setSaving(false);
      }
    },
    [readLocations, residentAssets, rootId, saving, selectedLocationKeys, updateClassifications],
  );

  return { saving, error, change };
}
