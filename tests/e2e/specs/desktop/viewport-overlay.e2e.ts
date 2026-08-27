import { expect } from '@wdio/globals';

interface ViewportProbe {
  readonly benchmark: unknown;
  readonly visibility: unknown;
  readonly worker: unknown;
}

interface ViewportGeometry {
  readonly windowWidth: number;
  readonly windowHeight: number;
  readonly viewport: {
    readonly x: number;
    readonly y: number;
    readonly width: number;
    readonly height: number;
  };
  readonly dpiScale: number;
  readonly theme: 'light' | 'dark';
}

function expectedPhysicalDimension(cssPixels: number, dpiScale: number): number {
  return Math.max(Math.ceil(Math.max(cssPixels, 1) * Math.max(dpiScale, 0.25)), 1);
}

async function presentNativeWindow(): Promise<void> {
  await browser.tauri.execute(async ({ core }) => {
    const payload = { label: 'main' };
    await core.invoke('plugin:app|app_show');
    await core.invoke('plugin:window|unminimize', payload);
    await core.invoke('plugin:window|show', payload);
    await core.invoke('plugin:window|set_focus', payload);
  });
  await browser.waitUntil(
    async () =>
      browser.tauri.execute(async ({ core }) => {
        const payload = { label: 'main' };
        const visible = await core.invoke('plugin:window|is_visible', payload);
        const minimized = await core.invoke('plugin:window|is_minimized', payload);
        return visible === true && minimized === false;
      }),
    { timeout: 5_000, interval: 50, timeoutMsg: 'Native E2E window was not presentable' },
  );
}

async function readViewportGeometry(): Promise<ViewportGeometry> {
  return browser.execute(() => {
    const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"] [role="listbox"]');
    const app = document.querySelector<HTMLElement>('[data-testid="atlas-app"]');
    if (!viewport || !app) throw new TypeError('Native viewport geometry is unavailable');
    const rect = viewport.getBoundingClientRect();
    const theme = app.dataset['theme'];
    if (theme !== 'light' && theme !== 'dark') throw new TypeError('Application theme is unavailable');
    return {
      windowWidth: Math.max(window.innerWidth, 1),
      windowHeight: Math.max(window.innerHeight, 1),
      viewport: { x: rect.x, y: rect.y, width: Math.max(rect.width, 1), height: Math.max(rect.height, 1) },
      dpiScale: Math.max(window.devicePixelRatio, 0.25),
      theme,
    };
  });
}

async function synchronizeAtScale(geometry: ViewportGeometry, dpiScale: number): Promise<unknown> {
  return browser.tauri.execute(
    async ({ core }, payload) => {
      const { targetDpiScale, ...syncPayload } = payload;
      await core.invoke('viewport_sync', {
        payload: {
          ...syncPayload,
          dpiScale: targetDpiScale,
          layoutMode: 'grid',
          instanceCount: 3,
        },
      });
      return core.invoke('viewport_e2e_surface_snapshot');
    },
    { ...geometry, targetDpiScale: dpiScale },
  );
}

async function recoverFromSurfaceFault(
  geometry: ViewportGeometry,
  fault: 'lost' | 'outdated',
): Promise<unknown> {
  return browser.tauri.execute(
    async ({ core }, payload) => {
      await core.invoke('viewport_e2e_arm_surface_fault', { fault: payload.fault });
      await core.invoke('viewport_sync', {
        payload: {
          ...payload.geometry,
          layoutMode: 'grid',
          instanceCount: 3,
        },
      });
      return core.invoke('viewport_e2e_surface_snapshot');
    },
    { geometry, fault },
  );
}

describe('Infinite Viewer native viewport surface', () => {
  it('hydrates and renders the three bundled samples through the native pipeline', async () => {
    const app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed({ timeout: 15_000 });
    await presentNativeWindow();

    const scan = await browser.tauri.execute(async ({ core }) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
      const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
      if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
      const internals = Reflect.get(window, '__TAURI_INTERNALS__');
      const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
      if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
      const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
      if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');

      const folderGrantId = await core.invoke('library_open_sample_library');
      const result = await core.invoke('library_scan_folder', {
        folderGrantId,
        scanId: crypto.randomUUID(),
        onProgress: `__CHANNEL__:${callbackId}`,
      });
      const rootId = Reflect.get(result ?? {}, 'rootId');
      if (typeof rootId !== 'string') throw new TypeError('Sample scan did not return a root identifier');
      const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 32 });
      const assets = Reflect.get(page ?? {}, 'assets');
      const total = Reflect.get(page ?? {}, 'total');
      if (!Array.isArray(assets) || typeof total !== 'number') {
        throw new TypeError('Sample browse page is malformed');
      }
      Reflect.apply(hydrateLibrary, bridge, [
        { rootId, rootPath: 'bundled-samples', total, offset: 0, assets },
      ]);
      return { discoveredCount: Reflect.get(result ?? {}, 'discoveredCount'), rootId, total };
    });

    expect(scan.discoveredCount).toBe(3);
    expect(scan.total).toBe(3);

    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');

    let probe: ViewportProbe | null = null;
    try {
      await browser.waitUntil(
        async () => {
          probe = await browser.tauri.execute(async ({ core }) => ({
            benchmark: await core.invoke('viewport_benchmark_snapshot'),
            visibility: await core.invoke('viewport_visibility_snapshot'),
            worker: await core.invoke('media_worker_status'),
          }));
          const instanceCount = Number(Reflect.get(probe.benchmark ?? {}, 'instanceCount'));
          const frameIndex = Number(Reflect.get(probe.benchmark ?? {}, 'frameIndex'));
          const sceneRevision = Number(Reflect.get(probe.visibility ?? {}, 'sceneRevision'));
          const visibleItemIds = Reflect.get(probe.visibility ?? {}, 'visibleItemIds');
          const health = Reflect.get(probe.worker ?? {}, 'health');
          return (
            instanceCount === 3 &&
            frameIndex > 0 &&
            sceneRevision > 0 &&
            Array.isArray(visibleItemIds) &&
            visibleItemIds.length === 3 &&
            (health === 'ready' || health === 'busy')
          );
        },
        {
          timeout: 30_000,
          interval: 250,
          timeoutMsg: 'Native sample pipeline did not become visible',
        },
      );
    } catch (error: unknown) {
      throw new Error(`Native sample pipeline probe: ${JSON.stringify(probe)}`, { cause: error });
    }

    let cachedPreviewCount = 0;
    await browser.waitUntil(
      async () => {
        const page = await browser.tauri.execute(
          async ({ core }, rootId) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 32 }),
          scan.rootId,
        );
        const assets = Reflect.get(page ?? {}, 'assets');
        cachedPreviewCount = Array.isArray(assets)
          ? assets.filter((asset) => typeof Reflect.get(asset ?? {}, 'previewCachePath') === 'string').length
          : 0;
        return cachedPreviewCount === 3;
      },
      {
        timeout: 30_000,
        interval: 250,
        timeoutMsg: 'The native catalog did not expose all three cached previews',
      },
    );

    const report = $('[data-testid="diagnostic-console-report"]');
    await report.waitUntil(async () => (await report.getText()).includes('visibles 3'), {
      timeout: 30_000,
      timeoutMsg: 'The diagnostic report did not expose all three visible items',
    });
    expect(cachedPreviewCount).toBe(3);

    const geometry = await readViewportGeometry();
    const beforeDpiTransition = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_benchmark_snapshot'),
    );
    let previousFrameIndex = Number(Reflect.get(beforeDpiTransition ?? {}, 'frameIndex'));
    for (const dpiScale of [1.25, 1.75, geometry.dpiScale]) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each native surface transition must settle before the next.
      const snapshot = await synchronizeAtScale(geometry, dpiScale);
      const expectedOverlayWidth = expectedPhysicalDimension(geometry.viewport.width, dpiScale);
      const expectedOverlayHeight = expectedPhysicalDimension(geometry.viewport.height, dpiScale);
      const expectedSurfaceWidth =
        process.platform === 'win32'
          ? expectedOverlayWidth
          : expectedPhysicalDimension(geometry.windowWidth, dpiScale);
      const expectedSurfaceHeight =
        process.platform === 'win32'
          ? expectedOverlayHeight
          : expectedPhysicalDimension(geometry.windowHeight, dpiScale);
      expect(Reflect.get(snapshot ?? {}, 'dpiScale')).toBe(dpiScale);
      expect(Reflect.get(snapshot ?? {}, 'surfaceWidth')).toBe(expectedSurfaceWidth);
      expect(Reflect.get(snapshot ?? {}, 'surfaceHeight')).toBe(expectedSurfaceHeight);
      expect(Reflect.get(snapshot ?? {}, 'overlayWidth')).toBe(expectedOverlayWidth);
      expect(Reflect.get(snapshot ?? {}, 'overlayHeight')).toBe(expectedOverlayHeight);
      expect(Reflect.get(snapshot ?? {}, 'actualOverlayWidth')).toBe(expectedSurfaceWidth);
      expect(Reflect.get(snapshot ?? {}, 'actualOverlayHeight')).toBe(expectedSurfaceHeight);
      const frameIndex = Number(Reflect.get(snapshot ?? {}, 'frameIndex'));
      expect(frameIndex).toBeGreaterThan(previousFrameIndex);
      previousFrameIndex = frameIndex;
    }

    const afterDpiTransition = await browser.tauri.execute(async ({ core }) => ({
      benchmark: await core.invoke('viewport_benchmark_snapshot'),
      visibility: await core.invoke('viewport_visibility_snapshot'),
    }));
    expect(Reflect.get(afterDpiTransition.benchmark ?? {}, 'instanceCount')).toBe(3);
    expect(Reflect.get(afterDpiTransition.visibility ?? {}, 'visibleItemIds')).toHaveLength(3);

    let surfaceSnapshot = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_e2e_surface_snapshot'),
    );
    let recoveryCount = Number(Reflect.get(surfaceSnapshot ?? {}, 'surfaceRecoveryCount'));
    let recoveredFrameIndex = Number(Reflect.get(surfaceSnapshot ?? {}, 'frameIndex'));
    for (const fault of ['lost', 'outdated'] as const) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each injected surface fault must recover before the next.
      surfaceSnapshot = await recoverFromSurfaceFault(geometry, fault);
      expect(Reflect.get(surfaceSnapshot ?? {}, 'surfaceRecoveryCount')).toBe(recoveryCount + 1);
      const frameIndex = Number(Reflect.get(surfaceSnapshot ?? {}, 'frameIndex'));
      expect(frameIndex).toBeGreaterThan(recoveredFrameIndex);
      recoveryCount += 1;
      recoveredFrameIndex = frameIndex;
    }

    const afterSurfaceRecovery = await browser.tauri.execute(async ({ core }) => ({
      benchmark: await core.invoke('viewport_benchmark_snapshot'),
      visibility: await core.invoke('viewport_visibility_snapshot'),
    }));
    expect(Reflect.get(afterSurfaceRecovery.benchmark ?? {}, 'instanceCount')).toBe(3);
    expect(Reflect.get(afterSurfaceRecovery.visibility ?? {}, 'visibleItemIds')).toHaveLength(3);

    let lastTextureProbe: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          const deviceProbe = await browser.tauri.execute(async ({ core }) => ({
            surface: await core.invoke('viewport_e2e_surface_snapshot'),
            visibility: await core.invoke('viewport_visibility_snapshot'),
            worker: await core.invoke('media_worker_status'),
          }));
          lastTextureProbe = deviceProbe;
          return Number(Reflect.get(deviceProbe.surface ?? {}, 'texturedAssets')) === 3;
        },
        { timeout: 30_000, interval: 250, timeoutMsg: 'Initial renderer did not retain all three textures' },
      );
    } catch (error: unknown) {
      throw new Error(`Initial renderer texture probe: ${JSON.stringify(lastTextureProbe)}`, {
        cause: error,
      });
    }
    const beforeDeviceLoss = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_e2e_surface_snapshot'),
    );
    const previousRendererGeneration = Number(Reflect.get(beforeDeviceLoss ?? {}, 'rendererGeneration'));

    await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_destroy_device'));
    await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_emit_resume'));

    await browser.waitUntil(
      async () => {
        const deviceProbe = await browser.tauri.execute(async ({ core }) => ({
          surface: await core.invoke('viewport_e2e_surface_snapshot'),
          visibility: await core.invoke('viewport_visibility_snapshot'),
        }));
        const generation = Number(Reflect.get(deviceProbe.surface ?? {}, 'rendererGeneration'));
        const deviceLost = Reflect.get(deviceProbe.surface ?? {}, 'deviceLost');
        const texturedAssets = Number(Reflect.get(deviceProbe.surface ?? {}, 'texturedAssets'));
        const visibleItemIds = Reflect.get(deviceProbe.visibility ?? {}, 'visibleItemIds');
        return (
          generation === previousRendererGeneration + 1 &&
          deviceLost === false &&
          texturedAssets === 3 &&
          Array.isArray(visibleItemIds) &&
          visibleItemIds.length === 3
        );
      },
      {
        timeout: 30_000,
        interval: 250,
        timeoutMsg: 'Renderer did not recreate its device, scene, and cached previews after Windows resume',
      },
    );
  });
});
