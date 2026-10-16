import type { BrowseAsset, NormalizedCrop, RotationDirection } from '@infinite-viewer/contracts';
import { useCallback, useMemo, useState } from 'react';

import {
  effectiveCropAspect,
  isCropPresetActive,
  orientedSourceAspect,
  type CropDraft,
} from '../geometry-model';
import {
  calculateCenteredCropPreview,
  fitCropPreviewInsideRotation,
  rotateLibraryAssets,
  setLibraryAssetGeometry,
} from '../services/library-service';
import { useLibraryStore } from '../stores/use-library-store';

function currentDraftFor(asset: BrowseAsset, draft: CropDraft | null): CropDraft | null {
  return draft?.assetId === asset.assetId ? draft : null;
}

export function createCropPresetDraft(
  asset: BrowseAsset,
  currentDraft: CropDraft | null,
  aspectRatio: number | null,
): CropDraft {
  const draft = currentDraftFor(asset, currentDraft);
  const straightenDegrees = draft?.straightenDegrees ?? asset.straightenDegrees;
  const previewAsset = { ...asset, straightenDegrees };
  const targetAspect =
    aspectRatio ?? (Math.abs(straightenDegrees) > Number.EPSILON ? orientedSourceAspect(asset) : null);
  return {
    assetId: asset.assetId,
    aspectRatio,
    lockedAspectRatio: targetAspect ?? orientedSourceAspect(asset),
    crop: calculateCenteredCropPreview(previewAsset, targetAspect),
    straightenDegrees,
  };
}

export function createStraightenCropDraft(
  asset: BrowseAsset,
  currentDraft: CropDraft | null,
  straightenDegrees: number,
): CropDraft {
  const draft = currentDraftFor(asset, currentDraft);
  const clamped = Math.min(Math.max(straightenDegrees, -45), 45);
  const aspectRatio = draft
    ? draft.aspectRatio
    : isCropPresetActive(asset, null)
      ? null
      : effectiveCropAspect(asset);
  const targetAspect = aspectRatio ?? orientedSourceAspect(asset);
  if (targetAspect === null) {
    throw new Error('Les dimensions de l’image sont nécessaires pour le redressement.');
  }
  const currentCrop = draft ? draft.crop : asset.crop;
  const crop = fitCropPreviewInsideRotation(
    asset,
    currentCrop ?? calculateCenteredCropPreview({ ...asset, straightenDegrees: clamped }, targetAspect),
    clamped,
  );
  return {
    assetId: asset.assetId,
    aspectRatio,
    lockedAspectRatio: draft ? draft.lockedAspectRatio : targetAspect,
    crop,
    straightenDegrees: clamped,
  };
}

export function draftForLocation<T>(
  draft: { readonly key: string | null; readonly value: T | null },
  selectedLocationKey: string | null,
): T | null {
  return draft.key === selectedLocationKey ? draft.value : null;
}

export function createFreeCropDraft(asset: BrowseAsset, currentDraft: CropDraft | null): CropDraft {
  const draft = currentDraftFor(asset, currentDraft);
  return {
    assetId: asset.assetId,
    aspectRatio: draft?.aspectRatio ?? effectiveCropAspect(asset),
    lockedAspectRatio: null,
    crop: draft?.crop ??
      asset.crop ?? {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
      },
    straightenDegrees: draft?.straightenDegrees ?? asset.straightenDegrees,
  };
}

export interface AssetGeometryCropPreview {
  readonly assetId: string;
  readonly crop: NormalizedCrop | null;
  readonly straightenDegrees: number;
  readonly lockedAspectRatio: number | null;
}

export interface UseAssetGeometryEditorOptions {
  readonly onPersist?: () => Promise<void>;
  readonly selectedLocationKey: string | null;
  readonly selectedAsset: BrowseAsset | null;
  readonly selectedContentAssets: ReadonlyArray<BrowseAsset>;
}

export interface AssetGeometryEditor {
  readonly saving: boolean;
  readonly error: string | null;
  readonly draft: CropDraft | null;
  readonly displayAsset: BrowseAsset | null;
  readonly cropPreview: AssetGeometryCropPreview | null;
  readonly rotate: (direction: RotationDirection) => Promise<void>;
  readonly setCrop: (aspectRatio: number | null) => void;
  readonly setStraighten: (straightenDegrees: number) => void;
  readonly setFreeCrop: () => void;
  readonly updateCropPreview: (assetId: string, crop: NormalizedCrop) => void;
  readonly applyCrop: () => Promise<void>;
  readonly cancelCrop: () => void;
  readonly discardCrop: () => void;
}

export function useAssetGeometryEditor({
  onPersist,
  selectedLocationKey,
  selectedAsset,
  selectedContentAssets,
}: UseAssetGeometryEditorOptions): AssetGeometryEditor {
  const updateGeometry = useLibraryStore((state) => state.updateGeometry);
  const updateGeometries = useLibraryStore((state) => state.updateGeometries);
  const [saving, setSaving] = useState(false);
  const [errorState, setErrorState] = useState<{
    readonly key: string | null;
    readonly value: string | null;
  }>({ key: selectedLocationKey, value: null });
  const [draftState, setDraftState] = useState<{
    readonly key: string | null;
    readonly value: CropDraft | null;
  }>({ key: selectedLocationKey, value: null });
  const error = draftForLocation(errorState, selectedLocationKey);
  const draft = draftForLocation(draftState, selectedLocationKey);
  const setError = useCallback(
    (value: string | null) => setErrorState({ key: selectedLocationKey, value }),
    [selectedLocationKey],
  );
  const setDraft = useCallback(
    (value: CropDraft | null | ((current: CropDraft | null) => CropDraft | null)) => {
      setDraftState((current) => ({
        key: selectedLocationKey,
        value: typeof value === 'function' ? value(draftForLocation(current, selectedLocationKey)) : value,
      }));
    },
    [selectedLocationKey],
  );

  const displayAsset = useMemo(() => {
    if (!selectedAsset || draft?.assetId !== selectedAsset.assetId) return selectedAsset;
    return {
      ...selectedAsset,
      crop: draft.crop,
      straightenDegrees: draft.straightenDegrees,
    };
  }, [draft, selectedAsset]);

  const cropPreview = useMemo<AssetGeometryCropPreview | null>(
    () =>
      draft && selectedAsset?.assetId === draft.assetId
        ? {
            assetId: draft.assetId,
            crop: draft.crop,
            straightenDegrees: draft.straightenDegrees,
            lockedAspectRatio: draft.lockedAspectRatio,
          }
        : null,
    [draft, selectedAsset?.assetId],
  );

  const rotate = useCallback(
    async (direction: RotationDirection) => {
      if (selectedContentAssets.length === 0 || saving || draft) return;
      setSaving(true);
      setError(null);
      try {
        const persisted = await rotateLibraryAssets(
          { assetIds: selectedContentAssets.map((asset) => asset.assetId), direction },
          selectedContentAssets,
        );
        if (onPersist) await onPersist();
        else updateGeometries(persisted);
      } catch (cause: unknown) {
        setError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        setSaving(false);
      }
    },
    [draft, onPersist, saving, selectedContentAssets, setError, updateGeometries],
  );

  const setCrop = useCallback(
    (aspectRatio: number | null) => {
      if (!selectedAsset || saving) return;
      try {
        setDraft(createCropPresetDraft(selectedAsset, draft, aspectRatio));
        setError(null);
      } catch (cause: unknown) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    },
    [draft, saving, selectedAsset, setDraft, setError],
  );

  const setStraighten = useCallback(
    (straightenDegrees: number) => {
      if (!selectedAsset || saving || !Number.isFinite(straightenDegrees)) return;
      try {
        setDraft(createStraightenCropDraft(selectedAsset, draft, straightenDegrees));
        setError(null);
      } catch (cause: unknown) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    },
    [draft, saving, selectedAsset, setDraft, setError],
  );

  const setFreeCrop = useCallback(() => {
    if (!selectedAsset || saving) return;
    setDraft(createFreeCropDraft(selectedAsset, draft));
    setError(null);
  }, [draft, saving, selectedAsset, setDraft, setError]);

  const updateCropPreview = useCallback(
    (assetId: string, crop: NormalizedCrop) => {
      setDraft((current) => (current?.assetId === assetId ? { ...current, crop } : current));
    },
    [setDraft],
  );

  const applyCrop = useCallback(async () => {
    if (!selectedAsset || !draft || draft.assetId !== selectedAsset.assetId) return;
    setSaving(true);
    setError(null);
    try {
      const persisted = await setLibraryAssetGeometry(
        {
          assetId: selectedAsset.assetId,
          crop: draft.crop,
          straightenDegrees: draft.straightenDegrees,
        },
        selectedAsset,
      );
      if (onPersist) await onPersist();
      else updateGeometry(persisted);
      setDraft(null);
    } catch (cause: unknown) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setSaving(false);
    }
  }, [draft, onPersist, selectedAsset, setDraft, setError, updateGeometry]);

  const cancelCrop = useCallback(() => {
    setDraft(null);
    setError(null);
  }, [setDraft, setError]);
  const discardCrop = useCallback(() => setDraft(null), [setDraft]);

  return {
    saving,
    error,
    draft,
    displayAsset,
    cropPreview,
    rotate,
    setCrop,
    setStraighten,
    setFreeCrop,
    updateCropPreview,
    applyCrop,
    cancelCrop,
    discardCrop,
  };
}
