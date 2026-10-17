import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Schema } from 'effect';
import {
  ViewportScenePayloadSchema,
  ViewportSyncPayloadSchema,
  type ViewportSyncResult,
} from '@infinite-viewer/contracts';
const invoke = vi.hoisted(() => vi.fn<(command: string, args: unknown) => Promise<unknown>>());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
const sync = Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
  windowWidth: 800,
  windowHeight: 600,
  viewport: { x: 0, y: 0, width: 800, height: 600 },
  dpiScale: 1,
  layoutMode: 'canvas',
  theme: 'dark',
  instanceCount: 1,
});
const scene = Schema.decodeUnknownSync(ViewportScenePayloadSchema)({
  totalAssets: 0,
  windowOffset: 0,
  windowLimit: 0,
  assets: [],
});
const fixture: ViewportSyncResult = {
  ready: true,
  backend: 'e2e-transport-fixture',
  adapter: 'No GPU',
  rendererGeneration: 0,
  instanceCount: 0,
  frameIndex: 0,
  lastFrameCpuMs: 0,
};
beforeEach(() => {
  vi.resetModules();
  invoke.mockReset();
  vi.stubGlobal('window', {});
});
afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});
it('refuses readiness fixtures in production even with an ambient E2E override', async () => {
  vi.stubEnv('MODE', 'production');
  vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
  const service = await import('./viewport-service');
  expect(() => service.installViewportSyncE2EAdapter(() => fixture)).toThrow(/E2E build/);
  expect((await service.syncViewport(sync)).ready).toBe(false);
  expect((await service.setViewportScene(scene)).ready).toBe(false);
});
it('opts in to browser readiness explicitly and restores the fallback when disabled', async () => {
  vi.stubEnv('MODE', 'e2e');
  const service = await import('./viewport-service');
  service.installViewportSyncE2EAdapter(() => fixture);
  expect(await service.syncViewport(sync)).toEqual(fixture);
  expect(await service.setViewportScene(scene)).toEqual(fixture);
  service.installViewportSyncE2EAdapter(() => null);
  expect((await service.syncViewport(sync)).ready).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});
it('always gives the real Tauri runtime priority over a configured browser fixture', async () => {
  vi.stubEnv('MODE', 'e2e');
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
  const service = await import('./viewport-service');
  service.installViewportSyncE2EAdapter(() => fixture);
  const native = { ...fixture, backend: 'native-wgpu', rendererGeneration: 12 };
  invoke.mockResolvedValue(native);
  expect(await service.syncViewport(sync)).toEqual(native);
  expect(await service.setViewportScene(scene)).toEqual(native);
  expect(invoke).toHaveBeenCalledTimes(2);
});
