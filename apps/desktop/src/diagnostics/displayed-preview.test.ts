import { describe, expect, it } from 'vitest';

import {
  displayedPreviewSampleRatio,
  displayedPreviewVerdict,
  formatDisplayedPreviewLine,
  gpuPreviewFromSnapshot,
  mergeDisplayedPreviewProbe,
  type DiagnosticDisplayedPreview,
  type DisplayedPreviewSnapshot,
} from './displayed-preview';

function preview(
  overrides: Partial<DiagnosticDisplayedPreview> &
    Pick<DiagnosticDisplayedPreview, 'sourceWidth' | 'sourceHeight' | 'lods'>,
): DiagnosticDisplayedPreview {
  return {
    itemId: 'item',
    fileName: 'sunset.jpg',
    requestedLods: [160, 640, 1280, 4096],
    gpu: {
      itemId: 'item',
      residentWidth: 1280,
      residentHeight: 853,
      residentLod: 1280,
      storage: 'atlas',
      uploadLod: null,
      uploadPercent: null,
      pendingUploads: 0,
      deferredUploads: 0,
      screenCssWidth: 1420,
      screenCssHeight: 947,
      dpiScale: 2,
    },
    ...overrides,
  };
}

function gpuSnapshot(overrides: Partial<DisplayedPreviewSnapshot> = {}): DisplayedPreviewSnapshot {
  return {
    itemId: 'item',
    label: 'sunset.jpg',
    sourceWidth: 6000,
    sourceHeight: 4000,
    residentWidth: 1280,
    residentHeight: 853,
    residentLod: 1280,
    storage: 'atlas',
    uploadLod: null,
    uploadPercent: null,
    pendingUploads: 0,
    deferredUploads: 0,
    screenCssWidth: 1420,
    screenCssHeight: 947,
    dpiScale: 2,
    ...overrides,
  };
}

describe('gpuPreviewFromSnapshot', () => {
  it('omits previewLimited when the native flag is absent and keeps explicit true and false', () => {
    const absent = gpuPreviewFromSnapshot(gpuSnapshot());
    const limited = gpuPreviewFromSnapshot(gpuSnapshot({ previewLimited: true }));
    const complete = gpuPreviewFromSnapshot(gpuSnapshot({ previewLimited: false }));

    expect(Object.hasOwn(absent, 'previewLimited')).toBe(false);
    expect(absent.previewLimited).toBeUndefined();
    expect(limited.previewLimited).toBe(true);
    expect(Object.hasOwn(limited, 'previewLimited')).toBe(true);
    expect(complete.previewLimited).toBe(false);
    expect(Object.hasOwn(complete, 'previewLimited')).toBe(true);
  });
});

describe('displayed preview diagnostic', () => {
  it('names streaming GPU uploads instead of a generic blur', () => {
    const displayed = preview({
      sourceWidth: 6000,
      sourceHeight: 4000,
      lods: [
        { lod: 160, origin: 'cache' },
        { lod: 640, origin: 'decode' },
        { lod: 1280, origin: 'decode' },
        { lod: 4096, origin: 'pending' },
      ],
      gpu: {
        itemId: 'item',
        residentWidth: 1280,
        residentHeight: 853,
        residentLod: 1280,
        storage: 'atlas',
        uploadLod: 4096,
        uploadPercent: 41,
        pendingUploads: 1,
        deferredUploads: 0,
        screenCssWidth: 1420,
        screenCssHeight: 947,
        dpiScale: 2,
      },
    });
    expect(displayedPreviewVerdict(displayed)).toBe('streaming GPU 41 % (LOD 4096)');
    expect(formatDisplayedPreviewLine(displayed)).toContain('streaming GPU 41 %');
  });

  it('names decode latency when a higher LOD is still queued', () => {
    const displayed = preview({
      sourceWidth: 6000,
      sourceHeight: 4000,
      lods: [
        { lod: 160, origin: 'cache' },
        { lod: 640, origin: 'decode' },
        { lod: 1280, origin: 'decode' },
        { lod: 4096, origin: 'pending' },
      ],
    });
    expect(displayedPreviewVerdict(displayed)).toBe('latence décodage (LOD progressive)');
  });

  it('names a cache-bound preview that is smaller than the screen', () => {
    const displayed = preview({
      sourceWidth: 6000,
      sourceHeight: 4000,
      requestedLods: [160],
      lods: [{ lod: 160, origin: 'cache' }],
      gpu: {
        itemId: 'item',
        residentWidth: 160,
        residentHeight: 107,
        residentLod: 160,
        storage: 'atlas',
        uploadLod: null,
        uploadPercent: null,
        pendingUploads: 0,
        deferredUploads: 0,
        screenCssWidth: 1420,
        screenCssHeight: 947,
        dpiScale: 2,
      },
    });
    expect(displayedPreviewSampleRatio(displayed)).toBeGreaterThan(2);
    expect(displayedPreviewVerdict(displayed)).toContain('cache trop petit');
  });

  it('reports undersampling when the GPU texture is smaller than physical pixels', () => {
    const displayed = preview({
      sourceWidth: 6000,
      sourceHeight: 4000,
      lods: [
        { lod: 160, origin: 'decode' },
        { lod: 640, origin: 'decode' },
        { lod: 1280, origin: 'decode' },
        { lod: 4096, origin: 'decode' },
      ],
    });
    expect(displayedPreviewVerdict(displayed)).toMatch(/sous-échantillonné ×2/);
    expect(formatDisplayedPreviewLine(displayed)).toContain('source 6000×4000');
    expect(formatDisplayedPreviewLine(displayed)).toContain('GPU 1280×853');
    expect(formatDisplayedPreviewLine(displayed)).toContain('2840×1894 px');
  });

  it('stays sharp when a complete texture is only magnified', () => {
    const displayed = preview({
      sourceWidth: 2000,
      sourceHeight: 1500,
      requestedLods: [2000],
      lods: [{ lod: 2000, origin: 'decode' }],
      gpu: {
        itemId: 'item',
        residentWidth: 2000,
        residentHeight: 1500,
        residentLod: 2000,
        storage: 'photoDetail',
        uploadLod: null,
        uploadPercent: null,
        pendingUploads: 0,
        deferredUploads: 0,
        screenCssWidth: 2000,
        screenCssHeight: 1500,
        dpiScale: 2,
        previewLimited: false,
      },
    });
    expect(displayedPreviewSampleRatio(displayed)).toBe(2);
    expect(displayedPreviewVerdict(displayed)).toBe('nette');
    expect(formatDisplayedPreviewLine(displayed)).not.toContain('sous-échantillonné');
  });

  it('names a 4096 texture at actual size of a larger source as undersampled', () => {
    const displayed = preview({
      sourceWidth: 6000,
      sourceHeight: 4000,
      requestedLods: [160, 4096],
      lods: [
        { lod: 160, origin: 'decode' },
        { lod: 4096, origin: 'decode' },
      ],
      gpu: {
        itemId: 'item',
        residentWidth: 4096,
        residentHeight: 2731,
        residentLod: 4096,
        storage: 'photoDetail',
        uploadLod: null,
        uploadPercent: null,
        pendingUploads: 0,
        deferredUploads: 0,
        screenCssWidth: 3000,
        screenCssHeight: 2000,
        dpiScale: 2,
        previewLimited: true,
      },
    });
    expect(displayedPreviewSampleRatio(displayed)).toBeCloseTo(6000 / 4096);
    expect(displayedPreviewVerdict(displayed)).toBe('sous-échantillonné ×1.5');
    expect(formatDisplayedPreviewLine(displayed)).toContain('source 6000×4000');
    expect(formatDisplayedPreviewLine(displayed)).toContain('GPU 4096×2731');
  });

  it('says the preview is sharp when coverage matches the screen', () => {
    const displayed = preview({
      sourceWidth: 2048,
      sourceHeight: 1365,
      lods: [{ lod: 2048, origin: 'decode' }],
      gpu: {
        itemId: 'item',
        residentWidth: 2048,
        residentHeight: 1365,
        residentLod: 2048,
        storage: 'photoDetail',
        uploadLod: null,
        uploadPercent: null,
        pendingUploads: 0,
        deferredUploads: 0,
        screenCssWidth: 900,
        screenCssHeight: 600,
        dpiScale: 2,
      },
    });
    expect(displayedPreviewVerdict(displayed)).toBe('nette');
  });

  it('names a failed fine LOD and a deferred GPU upload', () => {
    expect(
      displayedPreviewVerdict(
        preview({
          sourceWidth: 6000,
          sourceHeight: 4000,
          lods: [
            { lod: 160, origin: 'cache' },
            { lod: 4096, origin: 'failed' },
          ],
        }),
      ),
    ).toBe('échec du LOD fin');
    expect(
      displayedPreviewVerdict(
        preview({
          sourceWidth: 6000,
          sourceHeight: 4000,
          lods: [
            { lod: 160, origin: 'cache' },
            { lod: 1280, origin: 'decode' },
          ],
          gpu: {
            itemId: 'item',
            residentWidth: 1280,
            residentHeight: 853,
            residentLod: 1280,
            storage: 'atlas',
            uploadLod: 4096,
            uploadPercent: null,
            pendingUploads: 0,
            deferredUploads: 1,
            screenCssWidth: 1420,
            screenCssHeight: 947,
            dpiScale: 2,
          },
        }),
      ),
    ).toBe('upload GPU différé');
  });

  it('keeps decode origins when a browser snapshot has no GPU texture', () => {
    const previous = preview({
      sourceWidth: 2000,
      sourceHeight: 1200,
      lods: [
        { lod: 160, origin: 'cache' },
        { lod: 1280, origin: 'pending' },
      ],
    });
    const merged = mergeDisplayedPreviewProbe(
      previous,
      gpuSnapshot({
        itemId: null,
        label: null,
        sourceWidth: null,
        sourceHeight: null,
        residentWidth: null,
        residentHeight: null,
        residentLod: null,
        storage: 'none',
        screenCssWidth: null,
        screenCssHeight: null,
        dpiScale: 1,
      }),
    );
    expect(merged.fileName).toBe('sunset.jpg');
    expect(merged.lods).toEqual(previous.lods);
    expect(merged.gpu?.residentWidth).toBe(1280);
  });

  it('drops stale lods when the active item changes', () => {
    const merged = mergeDisplayedPreviewProbe(
      preview({
        itemId: 'item-a',
        sourceWidth: 2000,
        sourceHeight: 1200,
        lods: [{ lod: 160, origin: 'cache' }],
      }),
      gpuSnapshot({
        itemId: 'item-b',
        label: 'next.jpg',
        sourceWidth: 4000,
        sourceHeight: 3000,
        residentWidth: 160,
        residentHeight: 120,
        residentLod: 160,
      }),
    );
    expect(merged.itemId).toBe('item-b');
    expect(merged.fileName).toBe('next.jpg');
    expect(merged.lods).toEqual([]);
    expect(merged.gpu?.residentLod).toBe(160);
  });

  it('keeps the native preview-limited flag with the active image', () => {
    const merged = mergeDisplayedPreviewProbe(
      preview({
        sourceWidth: 6000,
        sourceHeight: 4000,
        lods: [{ lod: 4096, origin: 'decode' }],
      }),
      gpuSnapshot({
        residentWidth: 4096,
        residentHeight: 2731,
        residentLod: 4096,
        storage: 'photoDetail',
        screenCssWidth: 3000,
        screenCssHeight: 2000,
        previewLimited: true,
      }),
    );
    expect(merged.gpu?.previewLimited).toBe(true);
    expect(displayedPreviewVerdict(merged)).toBe('sous-échantillonné ×1.5');

    const magnified = mergeDisplayedPreviewProbe(
      merged,
      gpuSnapshot({
        sourceWidth: 2000,
        sourceHeight: 1500,
        residentWidth: 2000,
        residentHeight: 1500,
        residentLod: 2000,
        storage: 'photoDetail',
        screenCssWidth: 2000,
        screenCssHeight: 1500,
        previewLimited: false,
      }),
    );
    expect(magnified.gpu?.previewLimited).toBe(false);
    expect(displayedPreviewVerdict(magnified)).toBe('nette');
  });

  it('formats an empty active image', () => {
    expect(formatDisplayedPreviewLine(null)).toBe('Affichage (pas d’image active)');
  });
});
