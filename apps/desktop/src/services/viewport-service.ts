import type {
  BenchmarkSnapshot,
  ViewportAccessibilitySnapshot,
  ViewportCameraResetPayload,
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
} from '@infinite-viewer/contracts';
import { VIEWPORT_COMMANDS } from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';

import { lastInputWasKeyboard } from '../input-modality';

const browserFallback: ViewportSyncResult = {
  ready: false,
  backend: 'browser-fallback',
  adapter: 'No native wgpu surface',
  rendererGeneration: 0,
  instanceCount: 50_000,
  frameIndex: 0,
  lastFrameCpuMs: 0,
};

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

export async function syncViewport(payload: ViewportSyncPayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: payload.instanceCount };
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.sync, { payload });
}

export async function setViewportScene(payload: ViewportScenePayload): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return { ...browserFallback, instanceCount: payload.assets.length };
  }

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.setScene, { payload });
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

  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.revealItem, {
    payload: { ...payload, instant: payload.instant ?? lastInputWasKeyboard() },
  });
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
    return { visibleItemIds: [], overscanItemIds: [], sceneRevision: 0 };
  }

  return invoke<ViewportVisibilitySnapshot>(VIEWPORT_COMMANDS.visibilitySnapshot);
}

export async function resetViewportCamera(): Promise<ViewportSyncResult> {
  if (!hasTauriRuntime()) {
    return browserFallback;
  }

  const payload: ViewportCameraResetPayload = { instant: lastInputWasKeyboard() };
  return invoke<ViewportSyncResult>(VIEWPORT_COMMANDS.resetCamera, { payload });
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
