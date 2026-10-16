export type DiagnosticLodOrigin = 'cache' | 'decode' | 'pending' | 'failed';
export type DiagnosticPreviewStorage = 'atlas' | 'photoDetail' | 'none';

export interface DiagnosticPreviewLod {
  readonly lod: number;
  readonly origin: DiagnosticLodOrigin;
}

export interface DiagnosticGpuPreview {
  readonly itemId: string | null;
  readonly residentWidth: number | null;
  readonly residentHeight: number | null;
  readonly residentLod: number | null;
  readonly storage: DiagnosticPreviewStorage;
  readonly uploadLod: number | null;
  readonly uploadPercent: number | null;
  readonly pendingUploads: number;
  readonly deferredUploads: number;
  readonly screenCssWidth: number | null;
  readonly screenCssHeight: number | null;
  readonly dpiScale: number;
  /** Rust `preview_is_limited`. Absent when this probe has no native snapshot. */
  readonly previewLimited?: boolean;
}

export interface DiagnosticDisplayedPreview {
  readonly itemId: string | null;
  readonly fileName: string | null;
  readonly sourceWidth: number | null;
  readonly sourceHeight: number | null;
  readonly requestedLods: ReadonlyArray<number>;
  readonly lods: ReadonlyArray<DiagnosticPreviewLod>;
  readonly gpu: DiagnosticGpuPreview | null;
}

export interface DisplayedPreviewGpuSnapshot {
  readonly itemId: string | null;
  readonly residentWidth: number | null;
  readonly residentHeight: number | null;
  readonly residentLod: number | null;
  readonly storage: DiagnosticPreviewStorage;
  readonly uploadLod: number | null;
  readonly uploadPercent: number | null;
  readonly pendingUploads: number;
  readonly deferredUploads: number;
  readonly screenCssWidth: number | null;
  readonly screenCssHeight: number | null;
  readonly dpiScale: number;
  /** Rust `preview_is_limited`. Absent when this probe has no native snapshot. */
  readonly previewLimited?: boolean;
}

export interface DisplayedPreviewSnapshot extends DisplayedPreviewGpuSnapshot {
  readonly label: string | null;
  readonly sourceWidth: number | null;
  readonly sourceHeight: number | null;
}

export function gpuPreviewFromSnapshot(snapshot: DisplayedPreviewGpuSnapshot): DiagnosticGpuPreview {
  const preview: DiagnosticGpuPreview = {
    itemId: snapshot.itemId,
    residentWidth: snapshot.residentWidth,
    residentHeight: snapshot.residentHeight,
    residentLod: snapshot.residentLod,
    storage: snapshot.storage,
    uploadLod: snapshot.uploadLod,
    uploadPercent: snapshot.uploadPercent,
    pendingUploads: snapshot.pendingUploads,
    deferredUploads: snapshot.deferredUploads,
    screenCssWidth: snapshot.screenCssWidth,
    screenCssHeight: snapshot.screenCssHeight,
    dpiScale: snapshot.dpiScale,
  };
  // exactOptionalPropertyTypes: an absent native flag must stay omitted.
  // Assigning `undefined` would erase the distinction between false and unknown.
  if (snapshot.previewLimited === undefined) return preview;
  return { ...preview, previewLimited: snapshot.previewLimited };
}

function snapshotHasGpuSignal(snapshot: DisplayedPreviewGpuSnapshot): boolean {
  return (
    snapshot.storage !== 'none' ||
    snapshot.residentWidth !== null ||
    snapshot.uploadPercent !== null ||
    snapshot.pendingUploads > 0 ||
    snapshot.deferredUploads > 0
  );
}

export function mergeDisplayedPreviewProbe(
  previous: DiagnosticDisplayedPreview | null | undefined,
  snapshot: DisplayedPreviewSnapshot,
): DiagnosticDisplayedPreview {
  const sameItem =
    previous === undefined ||
    previous === null ||
    snapshot.itemId === null ||
    previous.itemId === null ||
    previous.itemId === snapshot.itemId;
  const gpu =
    snapshotHasGpuSignal(snapshot) || !sameItem ? gpuPreviewFromSnapshot(snapshot) : (previous?.gpu ?? null);
  if (!sameItem) {
    return {
      itemId: snapshot.itemId,
      fileName: snapshot.label,
      sourceWidth: snapshot.sourceWidth,
      sourceHeight: snapshot.sourceHeight,
      requestedLods: [],
      lods: [],
      gpu,
    };
  }
  return {
    itemId: previous?.itemId ?? snapshot.itemId,
    fileName: previous?.fileName ?? snapshot.label,
    sourceWidth: previous?.sourceWidth ?? snapshot.sourceWidth,
    sourceHeight: previous?.sourceHeight ?? snapshot.sourceHeight,
    requestedLods: previous?.requestedLods ?? [],
    lods: previous?.lods ?? [],
    gpu,
  };
}

export function displayedPreviewSampleRatio(displayed: DiagnosticDisplayedPreview): number | null {
  const gpu = displayed.gpu;
  if (!gpu?.residentWidth || !gpu.residentHeight || !gpu.screenCssWidth || !gpu.screenCssHeight) {
    return null;
  }
  const residentLong = Math.max(gpu.residentWidth, gpu.residentHeight);
  const physicalLong = Math.max(gpu.screenCssWidth, gpu.screenCssHeight) * Math.max(gpu.dpiScale, 0.25);
  if (residentLong <= 0 || physicalLong <= 0) return null;
  return physicalLong / residentLong;
}

export function displayedPreviewVerdict(displayed: DiagnosticDisplayedPreview): string {
  const gpu = displayed.gpu;
  const residentLod = gpu?.residentLod ?? 0;
  const higherPending = displayed.lods.some((entry) => entry.origin === 'pending' && entry.lod > residentLod);
  const higherFailed = displayed.lods.some((entry) => entry.origin === 'failed' && entry.lod > residentLod);
  const residentLodValue = gpu?.residentLod;
  const ratio = displayedPreviewSampleRatio(displayed);
  const cacheBound =
    typeof residentLodValue === 'number' &&
    displayed.lods.some((entry) => entry.lod === residentLodValue && entry.origin === 'cache') &&
    !displayed.lods.some((entry) => entry.lod > residentLodValue && entry.origin !== 'failed');

  if (typeof gpu?.uploadPercent === 'number' && gpu.uploadPercent < 100) {
    return `streaming GPU ${gpu.uploadPercent} % (LOD ${gpu.uploadLod ?? '?'})`;
  }
  if (higherFailed) return 'échec du LOD fin';
  if (
    (gpu?.storage === 'none' || gpu === null) &&
    displayed.lods.some((entry) => entry.origin === 'pending')
  ) {
    return 'latence décodage (pas encore à l’écran)';
  }
  if (higherPending) return 'latence décodage (LOD progressive)';
  if (gpu?.deferredUploads && gpu.deferredUploads > 0) return 'upload GPU différé';
  // A false flag is magnification of a texture that already holds the source.
  // An absent flag keeps the screen-to-texture ratio, which is all a browser probe has.
  const textureHoldsSource = gpu?.previewLimited === false;
  if (!textureHoldsSource && ratio !== null && ratio > 1.25 && cacheBound) {
    return `cache trop petit ×${ratio.toFixed(1)}`;
  }
  if (!textureHoldsSource && ratio !== null && ratio > 1.25) return `sous-échantillonné ×${ratio.toFixed(1)}`;
  if (gpu?.storage === 'none' || gpu === null) return 'pas encore à l’écran';
  return 'nette';
}

export function formatDisplayedPreviewLine(displayed: DiagnosticDisplayedPreview | null | undefined): string {
  if (!displayed) return 'Affichage (pas d’image active)';
  const name = displayed.fileName ?? 'image';
  const source =
    displayed.sourceWidth && displayed.sourceHeight
      ? `source ${displayed.sourceWidth}×${displayed.sourceHeight}`
      : 'source inconnue';
  const gpu = displayed.gpu;
  const resident =
    gpu?.residentWidth && gpu.residentHeight
      ? `GPU ${gpu.residentWidth}×${gpu.residentHeight} (LOD ${gpu.residentLod ?? '?'} ${storageLabel(gpu.storage)})`
      : 'GPU aucune texture';
  const requested = displayed.requestedLods.length
    ? `demandé ${displayed.requestedLods.join('/')}`
    : 'demandé n/d';
  const screen = formatScreenExtent(gpu);
  const lods = displayed.lods.map((entry) => `${entry.lod} ${originLabel(entry.origin)}`).join(' · ');
  const verdict = displayedPreviewVerdict(displayed);
  const lodSuffix = lods.length > 0 ? ` · LOD ${lods}` : '';
  return `Affichage ${name} · ${source} · ${resident} · ${requested} · ${screen} · ${verdict}${lodSuffix}`;
}

function formatScreenExtent(gpu: DiagnosticGpuPreview | null): string {
  if (!gpu?.screenCssWidth || !gpu.screenCssHeight) return 'écran n/d';
  const dpi = Math.max(gpu.dpiScale, 0.25);
  const physicalWidth = Math.round(gpu.screenCssWidth * dpi);
  const physicalHeight = Math.round(gpu.screenCssHeight * dpi);
  return `écran ${Math.round(gpu.screenCssWidth)}×${Math.round(gpu.screenCssHeight)} CSS @${dpi.toFixed(2)}× = ${physicalWidth}×${physicalHeight} px`;
}

const STORAGE_LABELS: Record<DiagnosticPreviewStorage, string> = {
  photoDetail: 'photo-detail',
  atlas: 'atlas',
  none: 'aucune',
};

const ORIGIN_LABELS: Record<DiagnosticLodOrigin, string> = {
  cache: 'cache',
  decode: 'décodage',
  pending: 'file',
  failed: 'échec',
};

function storageLabel(storage: DiagnosticPreviewStorage): string {
  return STORAGE_LABELS[storage];
}

function originLabel(origin: DiagnosticLodOrigin): string {
  return ORIGIN_LABELS[origin];
}
