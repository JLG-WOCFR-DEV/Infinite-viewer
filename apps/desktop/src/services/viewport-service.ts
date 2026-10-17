import type {
  BenchmarkSnapshot,
  ViewportAccessibilitySnapshot,
  ViewportDisplayedPreviewSnapshot,
  ViewportInputBatch,
  ViewportInputResult,
  ViewportPageWindow,
  ViewportPickPayload,
  ViewportPickResult,
  ViewportRevealPayload,
  ViewportVisibilitySnapshot,
  ViewportReplayResult,
  ViewportScenePayload,
  ViewportSyncPayload,
  ViewportSyncResult,
  ViewportGridDensityPayload,
  ViewportGridNavigatePayload,
  ViewportGridNavigateResult,
  ViewportGridSnapshot,
  ViewportFocusInspectPayload,
  ViewportFocusFitPolicyPayload,
  ViewportKeepViewPayload,
  ViewportCompareLinkPayload,
  ViewportBoardFitPayload,
  ViewportBoardFitResult,
  ViewportBoardOverviewRevealPayload,
  ViewportBoardOverviewRevealResult,
  ViewportBoardSelectionPayload,
  ViewportBoardSelectionResult,
} from '@infinite-viewer/contracts';
import {
  VIEWPORT_COMMANDS,
  PREVIEW_CACHE_COMMANDS,
  ViewportBoardFitPayloadSchema,
  ViewportBoardFitResultSchema,
  ViewportBoardOverviewRevealPayloadSchema,
  ViewportBoardOverviewRevealResultSchema,
  ViewportBoardSelectionPayloadSchema,
  ViewportBoardSelectionResultSchema,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import { isE2EMode } from '../e2e-mode';
import { ViewportColorReadoutSchema, type ViewportColorReadout } from '@infinite-viewer/contracts';

export async function setViewportPixelGrid(enabled: boolean): Promise<void> {
  if (!hasTauriRuntime()) return;
  await Effect.runPromise(Effect.tryPromise(() => invoke(VIEWPORT_COMMANDS.setPixelGrid, { enabled })));
}

export async function readViewportColor(payload: ViewportPickPayload): Promise<ViewportColorReadout> {
  if (!hasTauriRuntime()) throw new Error('La pipette est disponible dans l’application desktop.');
  return Effect.runPromise(
    Effect.tryPromise(() => invoke<unknown>(VIEWPORT_COMMANDS.readColor, { payload })).pipe(
      Effect.flatMap(Schema.decodeUnknown(ViewportColorReadoutSchema)),
    ),
  );
}

const browserFallback: ViewportSyncResult = {
  ready: false,
  backend: 'browser-fallback',
  adapter: 'No native wgpu surface',
  rendererGeneration: 0,
  instanceCount: 50_000,
  frameIndex: 0,
  lastFrameCpuMs: 0,
};

let syncE2EAdapter: (() => ViewportSyncResult | null) | null = null;
/** Explicit browser transport readiness; never replaces a real native surface. */
export function installViewportSyncE2EAdapter(adapter: () => ViewportSyncResult | null) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Viewport transport fixtures require an E2E build.');
  syncE2EAdapter = adapter;
}

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}
let boardSelectionAdapter: ((payload: ViewportBoardSelectionPayload) => Promise<unknown>) | null = null;
export function installBoardSelectionE2EAdapter(
  adapter: (payload: ViewportBoardSelectionPayload) => Promise<unknown>,
) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Selection fixtures require an E2E build.');
  boardSelectionAdapter = adapter;
}
export async function selectViewportBoard(
  payload: ViewportBoardSelectionPayload,
): Promise<ViewportBoardSelectionResult> {
  return Effect.runPromise(
    Effect.gen(function* () {
      const request = yield* Schema.decodeUnknown(ViewportBoardSelectionPayloadSchema)(payload);
      const raw = yield* Effect.tryPromise({
        try: () =>
          hasTauriRuntime()
            ? invoke<unknown>(VIEWPORT_COMMANDS.selectBoard, { payload: request })
            : boardSelectionAdapter
              ? boardSelectionAdapter(request)
              : Promise.reject(new Error('La sélection des moodboards nécessite l’application native.')),
        catch: (cause) => new Error('La sélection du moodboard n’a pas pu être actualisée.', { cause }),
      });
      const result = yield* Schema.decodeUnknown(ViewportBoardSelectionResultSchema)(raw);
      if (
        result.boardId.toLowerCase() !== request.boardContext.boardId.toLowerCase() ||
        result.revision !== request.boardContext.revision
      )
        return yield* Effect.fail(
          new Error('La sélection concerne un autre document ou une autre révision.'),
        );
      return result;
    }),
  );
}

export async function syncViewport(payload: ViewportSyncPayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return syncE2EAdapter?.() ?? { ...browserFallback, instanceCount: payload.instanceCount };
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.sync, { payload });
}

export async function setViewportScene(payload: ViewportScenePayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return syncE2EAdapter?.() ?? { ...browserFallback, instanceCount: payload.assets.length };
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setScene, { payload });
}

/** A semantic action; canonical fit geometry and animated camera never leave Rust. */
export async function fitViewportBoard(payload: ViewportBoardFitPayload): Promise<ViewportBoardFitResult> {
  if (!hasTauriRuntime())
    throw new Error('Le cadrage du document est disponible dans l’application desktop.');
  return Effect.runPromise(
    Schema.decodeUnknown(ViewportBoardFitPayloadSchema)(payload).pipe(
      Effect.flatMap((decoded) =>
        Effect.tryPromise(() => invoke(VIEWPORT_COMMANDS.fitBoard, { payload: decoded })),
      ),
      Effect.flatMap(Schema.decodeUnknown(ViewportBoardFitResultSchema)),
    ),
  );
}
export async function revealViewportBoardOverview(
  payload: ViewportBoardOverviewRevealPayload,
): Promise<ViewportBoardOverviewRevealResult> {
  if (!hasTauriRuntime()) throw new Error('L’aperçu spatial est disponible dans l’application desktop.');
  return Effect.runPromise(
    Schema.decodeUnknown(ViewportBoardOverviewRevealPayloadSchema)(payload).pipe(
      Effect.flatMap((decoded) =>
        Effect.tryPromise(() => invoke(VIEWPORT_COMMANDS.revealBoardOverview, { payload: decoded })),
      ),
      Effect.flatMap(Schema.decodeUnknown(ViewportBoardOverviewRevealResultSchema)),
    ),
  );
}

export async function pickViewportAsset(payload: ViewportPickPayload): Promise<ViewportPickResult> {
  if (!hasTauriRuntime()) {
    return { itemId: null };
  }

  return invoke<ViewportPickResult>(VIEWPORT_COMMANDS.pick, { payload });
}

export async function revealViewportItem(payload: ViewportRevealPayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return browserFallback;
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.revealItem, { payload });
}

export async function readViewportAccessibility(): Promise<ViewportAccessibilitySnapshot> {
  if (!hasTauriRuntime()) {
    return { nodes: [], sceneRevision: 0, totalAssets: 0 };
  }

  return invoke<ViewportAccessibilitySnapshot>(VIEWPORT_COMMANDS.accessibilitySnapshot);
}

export async function readViewportPageWindow(pageSize = 512, maxPages = 2): Promise<ViewportPageWindow> {
  if (!hasTauriRuntime()) {
    return { offset: 0, limit: 0, total: 0, sceneRevision: 0, virtualized: false };
  }

  return invoke<ViewportPageWindow>(VIEWPORT_COMMANDS.pageWindow, { pageSize, maxPages });
}

export async function readViewportVisibility(): Promise<ViewportVisibilitySnapshot> {
  if (!hasTauriRuntime()) {
    return {
      visibleItemIds: [],
      overscanItemIds: [],
      sceneRevision: 0,
      viewportCssWidth: 0,
      viewportCssHeight: 0,
      dpiScale: 1,
    };
  }

  return invoke<ViewportVisibilitySnapshot>(VIEWPORT_COMMANDS.visibilitySnapshot);
}

const EMPTY_DISPLAYED_PREVIEW: ViewportDisplayedPreviewSnapshot = {
  itemId: null,
  assetId: null,
  label: null,
  sourceWidth: null,
  sourceHeight: null,
  residentWidth: null,
  residentHeight: null,
  residentLod: null,
  storage: 'none',
  uploadLod: null,
  uploadPercent: null,
  pendingUploads: 0,
  deferredUploads: 0,
  screenCssWidth: null,
  zoomPercent: null,
  previewLimited: false,
  screenCssHeight: null,
  dpiScale: 1,
};

export async function readDisplayedPreview(): Promise<ViewportDisplayedPreviewSnapshot> {
  if (!hasTauriRuntime()) {
    return EMPTY_DISPLAYED_PREVIEW;
  }

  return invoke<ViewportDisplayedPreviewSnapshot>(VIEWPORT_COMMANDS.displayedPreview);
}

export async function resetViewportCamera(): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return browserFallback;
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.resetCamera);
}

export async function applyViewportInput(batch: ViewportInputBatch): Promise<ViewportInputResult> {
  if (!hasTauriRuntime()) {
    return {
      appliedEvents: batch.events.length,
      worldCenter: [0, 0],
      log2Zoom: -3,
      animating: false,
      cropUpdate: null,
      canvasPositionCommit: null,
      canvasSelectionCommit: null,
      canvasMarquee: null,
      viewport: browserFallback,
    };
  }

  return invoke<ViewportInputResult>(VIEWPORT_COMMANDS.applyInput, { batch });
}

export async function replayViewportInput(batch: ViewportInputBatch): Promise<ViewportReplayResult> {
  if (!hasTauriRuntime()) {
    return { appliedEvents: batch.events.length, worldCenter: [0, 0], log2Zoom: -3, animating: false };
  }

  return invoke<ViewportReplayResult>(VIEWPORT_COMMANDS.replayInput, { batch });
}

export async function readBenchmarkSnapshot(): Promise<BenchmarkSnapshot> {
  if (!hasTauriRuntime()) {
    return {
      frameIndex: 0,
      instanceCount: browserFallback.instanceCount,
      frameCpuMs: 0,
      frameSampleCount: 0,
      frameCpuP50Ms: 0,
      frameCpuP95Ms: 0,
      frameCpuP99Ms: 0,
      frameCpuMaxMs: 0,
      uploadBytes: 0,
    };
  }

  return invoke<BenchmarkSnapshot>(VIEWPORT_COMMANDS.benchmarkSnapshot);
}

export const DEFAULT_GRID_TARGET_HEIGHT = 164;

export async function setViewportGridDensity(
  payload: ViewportGridDensityPayload,
): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: browserFallback.instanceCount };
  }
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setGridDensity, { payload });
}

export async function navigateViewportGrid(
  payload: ViewportGridNavigatePayload,
): Promise<ViewportGridNavigateResult | null> {
  if (!hasTauriRuntime()) {
    return null;
  }
  return invoke<ViewportGridNavigateResult>(VIEWPORT_COMMANDS.navigateGrid, { payload });
}

export async function readViewportGridSnapshot(): Promise<ViewportGridSnapshot> {
  if (!hasTauriRuntime()) {
    return { targetHeight: DEFAULT_GRID_TARGET_HEIGHT, total: 0, items: [] };
  }
  return invoke<ViewportGridSnapshot>(VIEWPORT_COMMANDS.gridSnapshot);
}

export async function setViewportFocusInspect(
  payload: ViewportFocusInspectPayload,
): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: browserFallback.instanceCount };
  }
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setFocusInspect, { payload });
}

export async function setViewportCompareLink(
  payload: ViewportCompareLinkPayload,
): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: browserFallback.instanceCount };
  }
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setCompareLink, { payload });
}

export async function setViewportKeepView(payload: ViewportKeepViewPayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: browserFallback.instanceCount };
  }
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setKeepView, { payload });
}

export async function setViewportFocusFitPolicy(
  payload: ViewportFocusFitPolicyPayload,
): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: browserFallback.instanceCount };
  }
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setFocusFitPolicy, { payload });
}

export async function setPreviewCacheBudget(budgetBytes: number): Promise<number> {
  if (!hasTauriRuntime()) {
    return budgetBytes;
  }
  return invoke<number>(PREVIEW_CACHE_COMMANDS.setBudget, { payload: { budgetBytes } });
}
