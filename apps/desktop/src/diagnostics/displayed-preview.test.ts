import { describe, expect, it } from 'vitest';

import {
  displayedPreviewSampleRatio,
  displayedPreviewVerdict,
  formatDisplayedPreviewLine,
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

  it('formats an empty active image', () => {
    expect(formatDisplayedPreviewLine(null)).toBe('Affichage (pas d’image active)');
  });
});
