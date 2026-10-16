import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  PhotoInspectInfoSchema,
  ViewportDisplayedPreviewSnapshotSchema,
  ViewportColorReadoutSchema,
  ViewportFocusInspectPayloadSchema,
  ViewportInputResultSchema,
  ViewportScenePayloadSchema,
  ViewportSyncPayloadSchema,
  ViewportSyncResultSchema,
  ViewportVisibilitySnapshotSchema,
  ViewportBoardFitPayloadSchema,
  ViewportBoardOverviewRevealPayloadSchema,
  ViewportBoardOverviewRevealResultSchema,
  ViewportBoardSelectionPayloadSchema,
  ViewportBoardSelectionResultSchema,
} from './viewport';

describe('ViewportColorReadoutSchema', () => {
  it('decodes textual color metadata and rejects impossible sample values', () => {
    const sample = {
      itemId: 'photo-1',
      hex: '#112233',
      rgb: 'rgb(17, 34, 51)',
      opacityPercent: 100,
      x: 1,
      y: 2,
      sampleWidth: 64,
      sampleHeight: 48,
      sourceComplete: false,
    };
    expect(Schema.decodeUnknownSync(ViewportColorReadoutSchema)(sample)).toEqual(sample);
    expect(() => Schema.decodeUnknownSync(ViewportColorReadoutSchema)({ ...sample, x: -1 })).toThrow(/x/u);
    expect(() => Schema.decodeUnknownSync(ViewportColorReadoutSchema)({ ...sample, hex: 'invalid' })).toThrow(
      /ViewportColorReadout|hex|opacityPercent/u,
    );
    expect(() =>
      Schema.decodeUnknownSync(ViewportColorReadoutSchema)({ ...sample, opacityPercent: 101 }),
    ).toThrow(/ViewportColorReadout|hex|opacityPercent/u);
  });
});

describe('source-query viewport identity', () => {
  const rootId = '00000000-0000-4000-8000-000000000001';
  const queryId = '00000000-0000-4000-8000-000000000002';
  const itemId = '00000000-0000-4000-8000-000000000003';
  const assetId = '00000000-0000-4000-8000-000000000004';
  const locationKey = '00000000-0000-4000-8000-000000000005';
  const filter = { minimumRating: null, favoriteOnly: false, label: null };
  const payload = {
    sourceQueryContext: { queryId, revision: 7, filter },
    totalAssets: 1,
    windowOffset: 0,
    windowLimit: 32,
    assets: [
      {
        itemId,
        assetId,
        resource: { rootId, locationKey },
        layoutIndex: 0,
        aspectRatio: 2,
        quarterTurns: 0,
        straightenDegrees: 0,
        cropRect: [0, 0, 1, 1],
        cropEditing: false,
        cropAspectRatio: null,
        canvasRect: null,
        selected: true,
        active: true,
        accessibilityLabel: 'Image',
      },
    ],
  };
  it('keeps query/display IDs distinct from the actual catalogue resource IDs', () => {
    const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)(payload);
    expect(scene.sourceQueryContext?.queryId).toBe(queryId);
    expect(scene.assets[0]?.itemId).toBe(itemId);
    expect(scene.assets[0]?.resource).toEqual({ rootId, locationKey });
  });
  it('rejects simultaneous root/query scopes and unbound or malformed query display items', () => {
    const decode = Schema.decodeUnknownSync(ViewportScenePayloadSchema);
    expect(() =>
      decode({ ...payload, catalogContext: { rootId, collectionId: null, revision: 0, filter } }),
    ).toThrow(/content context/u);
    expect(() => decode({ ...payload, assets: [{ ...payload.assets[0], resource: null }] })).toThrow(
      /resource identities/u,
    );
    expect(() => decode({ ...payload, assets: [{ ...payload.assets[0], itemId: 'unbound' }] })).toThrow(
      /itemId/u,
    );
    expect(() =>
      decode({
        ...payload,
        sourceQueryContext: { ...payload.sourceQueryContext, revision: Number.MAX_SAFE_INTEGER + 1 },
      }),
    ).toThrow(/revision/u);
  });
});

describe('ViewportFocusInspectPayloadSchema', () => {
  it.each(['fit', 'fill', 'actual'])('accepts the native %s inspect command', (mode) => {
    expect(Schema.decodeUnknownSync(ViewportFocusInspectPayloadSchema)({ mode }).mode).toBe(mode);
  });

  it('rejects a mode that the native camera cannot resolve', () => {
    expect(() => Schema.decodeUnknownSync(ViewportFocusInspectPayloadSchema)({ mode: 'stretch' })).toThrow(
      /mode/u,
    );
  });
});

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
    expect(value.previewLimited).toBe(false);
  });

  it('keeps a limited preview distinct from the zoom scale', () => {
    const value = Schema.decodeUnknownSync(ViewportDisplayedPreviewSnapshotSchema)({
      itemId: null,
      assetId: null,
      label: null,
      sourceWidth: 6_000,
      sourceHeight: 4_000,
      residentWidth: 4_096,
      residentHeight: 2_731,
      residentLod: 4_096,
      storage: 'photoDetail',
      uploadLod: null,
      uploadPercent: null,
      pendingUploads: 0,
      deferredUploads: 0,
      screenCssWidth: 3_000,
      screenCssHeight: 2_000,
      dpiScale: 2,
      zoomPercent: 100,
      previewLimited: true,
    });
    expect(value.zoomPercent).toBe(100);
    expect(value.previewLimited).toBe(true);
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

describe('native document content scope', () => {
  const boardId = 'f137d983-a9c2-4d21-a527-b1a6b79b4c82';
  it('reveals an overview region with semantic coordinates and bounded counts', () => {
    const decode = Schema.decodeUnknownSync(ViewportBoardOverviewRevealPayloadSchema);
    expect(decode({ boardContext: { boardId, revision: 4 }, x: 24.5, y: 300 }).x).toBe(24.5);
    expect(() => decode({ boardContext: { boardId, revision: 4 }, x: Infinity, y: 300 })).toThrow(/finite/u);
    expect(() =>
      Schema.decodeUnknownSync(ViewportBoardOverviewRevealResultSchema)({ revealed: true, count: 100_001 }),
    ).toThrow(/100000/u);
  });
  it('keeps fit targets compact, revisioned and free of camera or rectangle data', () => {
    const decode = Schema.decodeUnknownSync(ViewportBoardFitPayloadSchema);
    const context = { boardContext: { boardId, revision: 4 } };
    expect(decode({ ...context, target: { type: 'all' } }).target).toEqual({ type: 'all' });
    expect(decode({ ...context, target: { type: 'allExcept', nodeIds: [boardId] } }).target).toEqual({
      type: 'allExcept',
      nodeIds: [boardId],
    });
    expect(() => decode({ ...context, target: { type: 'nodes', nodeIds: [boardId, boardId] } })).toThrow(
      /unique/u,
    );
    expect(() =>
      decode({ ...context, target: { type: 'nodes', nodeIds: Array.from({ length: 1025 }, () => boardId) } }),
    ).toThrow(/1024|unique/u);
    expect(() => decode({ ...context, target: { type: 'camera', rect: [0, 0, 1, 1] } })).toThrow(
      /all|nodes/u,
    );
  });
  it('accepts only the document identity and revision for native geometry loading', () => {
    const decode = Schema.decodeUnknownSync(ViewportScenePayloadSchema);
    const document = {
      boardContext: { boardId, revision: 4 },
      assets: [],
      totalAssets: 0,
      windowOffset: 0,
      windowLimit: 0,
    };
    expect(decode(document).boardContext?.boardId).toBe(boardId);
    expect(() =>
      decode({ ...document, boardContext: { boardId, revision: Number.MAX_SAFE_INTEGER + 1 } }),
    ).toThrow(/revision/u);
    expect(() =>
      decode({
        ...document,
        sourceQueryContext: {
          queryId: boardId,
          revision: 4,
          filter: { minimumRating: null, favoriteOnly: false, label: null },
        },
      }),
    ).toThrow(/content context/u);
  });
});

it('bounds native board selection actions and accepts selected fit without exposing IDs', () => {
  const boardId = 'd0000000-0000-4000-8000-000000000001';
  const decode = Schema.decodeUnknownSync(ViewportBoardSelectionPayloadSchema);
  expect(decode({ boardContext: { boardId, revision: 1 }, action: { type: 'all' } }).action.type).toBe('all');
  expect(() =>
    decode({ boardContext: { boardId, revision: 1 }, action: { type: 'point', x: -1, y: 2, toggle: false } }),
  ).toThrow(/./);
  expect(() =>
    decode({
      boardContext: { boardId, revision: 1 },
      action: { type: 'point', x: Infinity, y: 2, toggle: false },
    }),
  ).toThrow(/./);
  expect(() =>
    Schema.decodeUnknownSync(ViewportBoardSelectionResultSchema)({
      boardId,
      revision: 1,
      selectedCount: 100_001,
      activeNodeId: null,
    }),
  ).toThrow(/./);
  expect(
    Schema.decodeUnknownSync(ViewportBoardFitPayloadSchema)({
      boardContext: { boardId, revision: 1 },
      target: { type: 'selected' },
    }).target.type,
  ).toBe('selected');
});
