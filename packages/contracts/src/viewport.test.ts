import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  PhotoInspectInfoSchema,
  ViewportDisplayedPreviewSnapshotSchema,
  ViewportInputResultSchema,
  ViewportScenePayloadSchema,
  ViewportSyncPayloadSchema,
  ViewportSyncResultSchema,
  ViewportVisibilitySnapshotSchema,
} from './viewport';

describe('ViewportSyncPayloadSchema', () => {
  it('accepts a physical viewport contract', () => {
    const value = Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
      windowWidth: 1440,
      windowHeight: 900,
      viewport: { x: 232, y: 48, width: 928, height: 824 },
      dpiScale: 2,
      layoutMode: 'grid',
      theme: 'dark',
      instanceCount: 50_000,
    });

    expect(value.viewport.width).toBe(928);
    expect(value.instanceCount).toBe(50_000);
    expect(value.photoBackground).toBe('theme');
  });

  it('rejects an empty viewport', () => {
    expect(() =>
      Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
        windowWidth: 1440,
        windowHeight: 900,
        viewport: { x: 0, y: 0, width: 0, height: 0 },
        dpiScale: 1,
        layoutMode: 'grid',
        theme: 'dark',
        instanceCount: 50_000,
      }),
    ).toThrow(/positive/);
  });

  it('accepts the native two-to-six image comparison layout', () => {
    const value = Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
      windowWidth: 1440,
      windowHeight: 900,
      viewport: { x: 204, y: 44, width: 968, height: 830 },
      dpiScale: 2,
      layoutMode: 'compare',
      theme: 'light',
      instanceCount: 6,
    });
    expect(value.layoutMode).toBe('compare');
  });

  it('accepts a native catalog context without treating location keys as content ids', () => {
    const firstItem = '00000000-0000-4000-8000-000000000001';
    const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)({
      catalogContext: {
        rootId: '00000000-0000-4000-8000-000000000099',
        collectionId: null,
        filter: { minimumRating: null, favoriteOnly: false, label: null },
        revision: 3,
      },
      totalAssets: 1,
      windowOffset: 0,
      windowLimit: 1,
      assets: [
        {
          itemId: firstItem,
          assetId: 'shared-content-id',
          layoutIndex: 0,
          aspectRatio: 1.5,
          quarterTurns: 0,
          straightenDegrees: 0,
          cropRect: [0, 0, 1, 1],
          cropEditing: false,
          cropAspectRatio: null,
          canvasRect: null,
          selected: true,
          active: true,
          accessibilityLabel: 'Image 1',
        },
      ],
    });
    expect(scene.catalogContext?.revision).toBe(3);
    expect(scene.catalogContext?.folderPrefix).toBeNull();
    expect(scene.assets[0]?.itemId).toBe(firstItem);
    expect(scene.assets[0]?.assetId).toBe('shared-content-id');
    expect(scene.assets[0]?.vector).toBe(false);
  });

  it('keeps hardlink locations distinct while sharing one content asset', () => {
    const firstItem = '00000000-0000-4000-8000-000000000001';
    const secondItem = '00000000-0000-4000-8000-000000000002';
    const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)({
      totalAssets: 2,
      windowOffset: 0,
      windowLimit: 2,
      assets: [firstItem, secondItem].map((itemId, layoutIndex) => ({
        itemId,
        assetId: 'shared-content-id',
        layoutIndex,
        aspectRatio: 1.5,
        quarterTurns: 0,
        straightenDegrees: 0,
        cropRect: [0, 0, 1, 1],
        cropEditing: false,
        cropAspectRatio: null,
        canvasRect: layoutIndex === 0 ? ([-120, 80, 320, 180] as const) : null,
        selected: layoutIndex === 0,
        active: layoutIndex === 0,
        accessibilityLabel: `Image ${layoutIndex + 1}`,
      })),
    });
    expect(scene.assets.map((asset) => asset.itemId)).toEqual([firstItem, secondItem]);
    expect(new Set(scene.assets.map((asset) => asset.assetId))).toEqual(new Set(['shared-content-id']));
    expect(scene.assets[0]?.canvasRect).toEqual([-120, 80, 320, 180]);
  });

  it('decodes the renderer generation used to rearm previews after device loss', () => {
    const result = Schema.decodeUnknownSync(ViewportSyncResultSchema)({
      ready: true,
      backend: 'Vulkan',
      adapter: 'Test adapter',
      rendererGeneration: 2,
      instanceCount: 3,
      frameIndex: 42,
      lastFrameCpuMs: 0.5,
    });

    expect(result.rendererGeneration).toBe(2);
  });

  it('decodes one semantic Canvas group commit after native input', () => {
    const firstItem = '00000000-0000-4000-8000-000000000001';
    const secondItem = '00000000-0000-4000-8000-000000000002';
    const result = Schema.decodeUnknownSync(ViewportInputResultSchema)({
      appliedEvents: 3,
      worldCenter: [0, 0],
      log2Zoom: -3,
      animating: false,
      cropUpdate: null,
      canvasPositionCommit: {
        anchorItemId: firstItem,
        positions: [
          { itemId: firstItem, rect: [-120, 80, 320, 180] },
          { itemId: secondItem, rect: [240, 200, 160, 90] },
        ],
      },
      canvasSelectionCommit: null,
      canvasMarquee: null,
      viewport: {
        ready: true,
        backend: 'Vulkan',
        adapter: 'Test adapter',
        rendererGeneration: 2,
        instanceCount: 2,
        frameIndex: 42,
        lastFrameCpuMs: 0.5,
      },
    });

    expect(result.canvasPositionCommit?.positions).toHaveLength(2);
  });
});

describe('ViewportDisplayedPreviewSnapshotSchema', () => {
  it('decodes a diagnostic GPU coverage snapshot without pixels', () => {
    const value = Schema.decodeUnknownSync(ViewportDisplayedPreviewSnapshotSchema)({
      itemId: '00000000-0000-4000-8000-000000000001',
      assetId: 'asset-a',
      label: 'sunset.jpg',
      sourceWidth: 6_000,
      sourceHeight: 4_000,
      residentWidth: 1_280,
      residentHeight: 853,
      residentLod: 1_280,
      storage: 'atlas',
      uploadLod: 4_096,
      uploadPercent: 41,
      pendingUploads: 1,
      deferredUploads: 0,
      screenCssWidth: 1_420,
      screenCssHeight: 947,
      dpiScale: 2,
    });
    expect(value.storage).toBe('atlas');
    expect(value.residentWidth).toBe(1_280);
    expect(value.uploadPercent).toBe(41);
  });
});

describe('ViewportVisibilitySnapshotSchema', () => {
  it('includes the CSS viewport used to size Focus Fit previews', () => {
    const value = Schema.decodeUnknownSync(ViewportVisibilitySnapshotSchema)({
      visibleItemIds: ['00000000-0000-4000-8000-000000000001'],
      overscanItemIds: [],
      sceneRevision: 4,
      viewportCssWidth: 1_800,
      viewportCssHeight: 1_200,
      dpiScale: 2,
    });
    expect(value.viewportCssWidth).toBe(1_800);
    expect(value.dpiScale).toBe(2);
  });
});

describe('PhotoInspectInfoSchema', () => {
  it('accepts histogram bins and defaults a missing histogram to null', () => {
    const bins = Array.from({ length: 64 }, (_, index) => (index === 8 ? 12 : 0));
    const value = Schema.decodeUnknownSync(PhotoInspectInfoSchema)({
      fileSizeBytes: 2048,
      modifiedAtMs: 1_700_000_000_000,
      takenAt: null,
      camera: null,
      lens: null,
      focalLength: null,
      aperture: null,
      shutter: null,
      iso: null,
      colorProfile: null,
      histogram: { luma: bins, red: bins, green: bins, blue: bins },
    });
    expect(value.histogram?.luma).toHaveLength(64);
    expect(value.histogram?.luma[8]).toBe(12);
    expect(Object.keys(value)).not.toContain('path');
    const empty = Schema.decodeUnknownSync(PhotoInspectInfoSchema)({
      fileSizeBytes: 0,
      modifiedAtMs: null,
      takenAt: null,
      camera: null,
      lens: null,
      focalLength: null,
      aperture: null,
      shutter: null,
      iso: null,
      colorProfile: null,
    });
    expect(empty.histogram).toBeNull();
  });
});
