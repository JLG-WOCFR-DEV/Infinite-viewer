import { expect } from '@wdio/globals';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';

interface ViewportProbe {
  readonly benchmark: unknown;
  readonly occlusionVisible: unknown;
  readonly surface: unknown;
  readonly visibility: unknown;
  readonly windowState: unknown;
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
  await activateDesktopE2EApp();
  await browser.tauri.execute(
    async ({ core }, { presentOnMac }) => {
      const payload = { label: 'main' };
      await core.invoke('plugin:window|unminimize', payload);
      await core.invoke('plugin:window|hide', payload);
      await core.invoke('plugin:window|set_always_on_top', { ...payload, value: true });
      await core.invoke('plugin:app|app_show');
      await core.invoke('plugin:window|show', payload);
      if (presentOnMac) {
        await core.invoke('viewport_e2e_present');
      }
      await core.invoke('plugin:window|set_focus', payload);
    },
    { presentOnMac: process.platform === 'darwin' },
  );
  await browser.waitUntil(
    async () =>
      browser.tauri.execute(
        async ({ core }, { requireAlwaysOnTop }) => {
          const payload = { label: 'main' };
          const visible = await core.invoke('plugin:window|is_visible', payload);
          const minimized = await core.invoke('plugin:window|is_minimized', payload);
          const alwaysOnTop = await core.invoke('plugin:window|is_always_on_top', payload);
          return visible === true && minimized === false && (!requireAlwaysOnTop || alwaysOnTop === true);
        },
        { requireAlwaysOnTop: process.platform === 'win32' },
      ),
    { timeout: 5_000, interval: 50, timeoutMsg: 'Native E2E window was not presentable' },
  );
  if (process.platform === 'darwin') {
    let windowState: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          const result = await browser.tauri.execute(async ({ core }) => {
            await core.invoke('viewport_e2e_present');
            const state = await core.invoke('viewport_e2e_window_state');
            return { state };
          });
          windowState = result.state;
          return (
            Reflect.get(result.state ?? {}, 'windowVisible') === true &&
            Reflect.get(result.state ?? {}, 'windowOnActiveSpace') === true &&
            Number(Reflect.get(result.state ?? {}, 'frameWidth')) > 0 &&
            Number(Reflect.get(result.state ?? {}, 'frameHeight')) > 0
          );
        },
        {
          timeout: 10_000,
          interval: 100,
          timeoutMsg: 'Native E2E window did not become AppKit-visible',
        },
      );
    } catch (error: unknown) {
      throw new Error(`Native E2E AppKit window state: ${JSON.stringify(windowState)}`, { cause: error });
    }
  }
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
  await activateDesktopE2EApp();
  return browser.tauri.execute(
    async ({ core }, payload) => {
      const { targetDpiScale, ...syncPayload } = payload;
      return core.invoke('viewport_e2e_sync_and_surface_snapshot', {
        payload: {
          ...syncPayload,
          dpiScale: targetDpiScale,
          layoutMode: 'grid',
          instanceCount: 3,
        },
      });
    },
    { ...geometry, targetDpiScale: dpiScale },
  );
}

async function recoverFromSurfaceFault(
  geometry: ViewportGeometry,
  fault: 'lost' | 'outdated',
): Promise<unknown> {
  await activateDesktopE2EApp();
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
  it('hydrates and renders the three bundled samples through the native pipeline', async function () {
    this.timeout(180_000);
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
      const locationKeys = assets.map((asset) => Reflect.get(asset ?? {}, 'locationKey'));
      if (!locationKeys.every((locationKey) => typeof locationKey === 'string')) {
        throw new TypeError('Sample browse page has invalid location keys');
      }
      Reflect.apply(hydrateLibrary, bridge, [
        { rootId, rootPath: 'bundled-samples', total, offset: 0, assets },
      ]);
      return { discoveredCount: Reflect.get(result ?? {}, 'discoveredCount'), locationKeys, rootId, total };
    });

    expect(scan.discoveredCount).toBe(3);
    expect(scan.total).toBe(3);

    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');

    let probe: ViewportProbe | null = null;
    try {
      await browser.waitUntil(
        async () => {
          await activateDesktopE2EApp();
          probe = await browser.tauri.execute(
            async ({ core }, { presentOnMac }) => ({
              benchmark: await core.invoke('viewport_benchmark_snapshot'),
              occlusionVisible: presentOnMac
                ? await core.invoke('viewport_e2e_present')
                : await core.invoke('viewport_e2e_occlusion_visible'),
              surface: await core.invoke('viewport_e2e_surface_snapshot'),
              visibility: await core.invoke('viewport_visibility_snapshot'),
              windowState: await core.invoke('viewport_e2e_window_state'),
              worker: await core.invoke('media_worker_status'),
            }),
            { presentOnMac: process.platform === 'darwin' },
          );
          const instanceCount = Number(Reflect.get(probe.benchmark ?? {}, 'instanceCount'));
          const frameIndex = Number(Reflect.get(probe.benchmark ?? {}, 'frameIndex'));
          const sceneRevision = Number(Reflect.get(probe.visibility ?? {}, 'sceneRevision'));
          const visibleItemIds = Reflect.get(probe.visibility ?? {}, 'visibleItemIds');
          const health = Reflect.get(probe.worker ?? {}, 'health');
          const renderedFrameTarget = Reflect.get(probe.surface ?? {}, 'frameTarget');
          return (
            instanceCount === 3 &&
            frameIndex > 0 &&
            sceneRevision > 0 &&
            Array.isArray(visibleItemIds) &&
            visibleItemIds.length === 3 &&
            (renderedFrameTarget === 'surface' ||
              (probe.occlusionVisible === false && renderedFrameTarget === 'offscreenE2e')) &&
            (health === 'ready' || health === 'busy')
          );
        },
        {
          timeout: 45_000,
          interval: 250,
          timeoutMsg: 'Native sample pipeline did not become visible',
        },
      );
    } catch (error: unknown) {
      throw new Error(`Native sample pipeline probe: ${JSON.stringify(probe)}`, { cause: error });
    }

    let cachedPreviewCount = 0;
    let cacheProbe: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          cacheProbe = await browser.tauri.execute(async ({ core }, rootId) => {
            const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 32 });
            const assets = Reflect.get(page ?? {}, 'assets');
            const previewStates = Array.isArray(assets)
              ? assets.map((asset) => ({
                  camelCaseType: typeof Reflect.get(asset ?? {}, 'previewCachePath'),
                  snakeCaseType: typeof Reflect.get(asset ?? {}, 'preview_cache_path'),
                }))
              : [];
            return {
              assetCount: Array.isArray(assets) ? assets.length : -1,
              firstAssetKeys: Array.isArray(assets) && assets.length > 0 ? Object.keys(assets[0] ?? {}) : [],
              previewStates,
              worker: await core.invoke('media_worker_status'),
            };
          }, scan.rootId);
          const previewStates = Reflect.get(cacheProbe ?? {}, 'previewStates');
          cachedPreviewCount = Array.isArray(previewStates)
            ? previewStates.filter((state) => Reflect.get(state ?? {}, 'camelCaseType') === 'string').length
            : 0;
          return cachedPreviewCount === 3;
        },
        {
          timeout: 30_000,
          interval: 250,
          timeoutMsg: 'The native catalog did not expose all three cached previews',
        },
      );
    } catch (error: unknown) {
      throw new Error(`Native cached preview probe: ${JSON.stringify(cacheProbe)}`, { cause: error });
    }

    const diagnosticToggle = $('[data-testid="diagnostic-console-toggle"]');
    await activateDesktopE2EApp();
    await diagnosticToggle.click();
    const report = $('[data-testid="diagnostic-console-report"]');
    await report.waitForDisplayed();
    await report.waitUntil(async () => (await report.getText()).includes('visibles 3'), {
      timeout: 30_000,
      timeoutMsg: 'The diagnostic report did not expose all three visible items',
    });
    const closeDiagnosticButton = $('[data-testid="diagnostic-console-close"]');
    await activateDesktopE2EApp();
    await closeDiagnosticButton.waitForClickable();
    await closeDiagnosticButton.click();
    await $('[data-testid="atlas-diagnostic-console"]').waitForExist({
      reverse: true,
      timeout: 5_000,
      timeoutMsg: 'The diagnostic console did not close after its close button was clicked',
    });
    expect(cachedPreviewCount).toBe(3);

    await browser.execute((locationKeys) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing location selection bridge');
      for (const locationKey of locationKeys.slice(1)) {
        Reflect.apply(selectLocation, bridge, [locationKey, 'toggle']);
      }
    }, scan.locationKeys);
    const compare = $('[data-testid="layout-compare"]');
    await activateDesktopE2EApp();
    await compare.waitForEnabled();
    await compare.click();
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    let compareSnapshot: unknown = null;
    await browser.waitUntil(
      async () => {
        compareSnapshot = await browser.tauri.execute(async ({ core }) => ({
          accessibility: await core.invoke('viewport_accessibility_snapshot'),
          benchmark: await core.invoke('viewport_benchmark_snapshot'),
          visibility: await core.invoke('viewport_visibility_snapshot'),
        }));
        const instanceCount = Number(
          Reflect.get(Reflect.get(compareSnapshot ?? {}, 'benchmark') ?? {}, 'instanceCount'),
        );
        const visibleItemIds = Reflect.get(
          Reflect.get(compareSnapshot ?? {}, 'visibility') ?? {},
          'visibleItemIds',
        );
        return instanceCount === 3 && Array.isArray(visibleItemIds) && visibleItemIds.length === 3;
      },
      {
        timeout: 15_000,
        interval: 100,
        timeoutMsg: `Native Compare layout did not expose all three images: ${JSON.stringify(compareSnapshot)}`,
      },
    );
    const compareNodes = Reflect.get(Reflect.get(compareSnapshot ?? {}, 'accessibility') ?? {}, 'nodes');
    expect(Array.isArray(compareNodes)).toBe(true);
    expect(
      Array.isArray(compareNodes) &&
        compareNodes.every((node) => Reflect.get(node ?? {}, 'selected') === true),
    ).toBe(true);
    await expect($('[data-testid="active-image-position"]')).toHaveText('3 / 3');
    await activateDesktopE2EApp();
    await $('[data-testid="active-image-previous"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 3');
    let focusedCompareItemId: unknown = null;
    await browser.waitUntil(
      async () => {
        const nodes = await browser.tauri.execute(async ({ core }) => {
          const snapshot = await core.invoke('viewport_accessibility_snapshot');
          return Reflect.get(snapshot ?? {}, 'nodes');
        });
        const focusedNodes = Array.isArray(nodes)
          ? nodes.filter((node) => Reflect.get(node ?? {}, 'focused') === true)
          : [];
        focusedCompareItemId = Reflect.get(focusedNodes[0] ?? {}, 'itemId');
        return focusedNodes.length === 1 && focusedCompareItemId === scan.locationKeys[1];
      },
      {
        timeout: 5_000,
        interval: 50,
        timeoutMsg: `Native Compare did not activate its second image: ${String(focusedCompareItemId)}`,
      },
    );
    await activateDesktopE2EApp();
    await compare.click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');

    // Returning to Grid must preserve/reload every browse preview, including
    // when a larger Compare decode finishes after the layout has changed.
    for (let cycle = 0; cycle < 12; cycle += 1) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each real mode transition must complete before its inverse.
      await compare.click();
      // oxlint-disable-next-line eslint/no-await-in-loop -- Assert the actual UI transition before returning.
      await expect(app).toHaveAttribute('data-layout-mode', 'compare');
      // oxlint-disable-next-line eslint/no-await-in-loop -- Exercise the same native scene repeatedly without retries.
      await compare.click();
      // oxlint-disable-next-line eslint/no-await-in-loop -- Assert the actual Grid transition.
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      try {
        // oxlint-disable-next-line eslint/no-await-in-loop -- A lost browse texture must fail this cycle.
        await browser.waitUntil(
          async () => {
            const surface = await browser.tauri.execute(async ({ core }) =>
              core.invoke('viewport_e2e_surface_snapshot'),
            );
            return Number(Reflect.get(surface ?? {}, 'texturedAssets')) === 3;
          },
          {
            timeout: 5_000,
            interval: 50,
            timeoutMsg: `Grid lost a browse preview after Compare cycle ${cycle}`,
          },
        );
      } catch (cause: unknown) {
        // Observe residency only after the unchanged deadline fails; do not retry the assertion.
        // oxlint-disable-next-line eslint/no-await-in-loop -- Capture the failed native boundary before throwing.
        const failure = await browser.tauri.execute(async ({ core }) => {
          return {
            surface: await core.invoke('viewport_e2e_surface_snapshot'),
            visibility: await core.invoke('viewport_visibility_snapshot'),
            worker: await core.invoke('media_worker_status'),
          };
        });
        throw new Error(`Native Grid failure cycle ${cycle}: ${JSON.stringify(failure)}`, { cause });
      }
    }

    const geometry = await readViewportGeometry();
    // AppKit's full-size Metal host includes the titlebar safe area. Read the
    // independent NSWindow frame rather than treating CSS innerHeight as its size.
    const nativeWindow =
      process.platform === 'darwin'
        ? await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_window_state'))
        : null;
    const nativeWindowWidth = nativeWindow
      ? Number(Reflect.get(nativeWindow, 'frameWidth'))
      : geometry.windowWidth;
    const nativeWindowHeight = nativeWindow
      ? Number(Reflect.get(nativeWindow, 'frameHeight'))
      : geometry.windowHeight;
    expect(nativeWindowWidth).toBeGreaterThanOrEqual(geometry.windowWidth);
    expect(nativeWindowHeight).toBeGreaterThanOrEqual(geometry.windowHeight);
    const beforeDpiTransition = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_benchmark_snapshot'),
    );
    let previousFrameIndex = Number(Reflect.get(beforeDpiTransition ?? {}, 'frameIndex'));
    for (const dpiScale of [1.25, 1.75, geometry.dpiScale]) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each native surface transition must settle before the next.
      const snapshot = await synchronizeAtScale(geometry, dpiScale);
      const expectedOverlayWidth = expectedPhysicalDimension(geometry.viewport.width, dpiScale);
      const expectedOverlayHeight = expectedPhysicalDimension(geometry.viewport.height, dpiScale);
      const usesSiblingOverlay = process.platform === 'win32' || process.platform === 'linux';
      const expectedSurfaceWidth = usesSiblingOverlay
        ? expectedOverlayWidth
        : expectedPhysicalDimension(nativeWindowWidth, dpiScale);
      const expectedSurfaceHeight = usesSiblingOverlay
        ? expectedOverlayHeight
        : expectedPhysicalDimension(nativeWindowHeight, dpiScale);
      expect(Reflect.get(snapshot ?? {}, 'dpiScale')).toBe(dpiScale);
      expect(Reflect.get(snapshot ?? {}, 'surfaceWidth')).toBe(expectedSurfaceWidth);
      expect(Reflect.get(snapshot ?? {}, 'surfaceHeight')).toBe(expectedSurfaceHeight);
      expect(Reflect.get(snapshot ?? {}, 'overlayWidth')).toBe(expectedOverlayWidth);
      expect(Reflect.get(snapshot ?? {}, 'overlayHeight')).toBe(expectedOverlayHeight);
      // Simulating drawable DPI does not change the physical NSView or monitor.
      expect(Reflect.get(snapshot ?? {}, 'actualOverlayWidth')).toBe(
        usesSiblingOverlay
          ? expectedSurfaceWidth
          : expectedPhysicalDimension(nativeWindowWidth, geometry.dpiScale),
      );
      expect(Reflect.get(snapshot ?? {}, 'actualOverlayHeight')).toBe(
        usesSiblingOverlay
          ? expectedSurfaceHeight
          : expectedPhysicalDimension(nativeWindowHeight, geometry.dpiScale),
      );
      expect(Reflect.get(snapshot ?? {}, 'overlayX')).toBe(Math.round(geometry.viewport.x * dpiScale));
      expect(Reflect.get(snapshot ?? {}, 'overlayY')).toBe(
        Math.round(
          (geometry.viewport.y + (usesSiblingOverlay ? 0 : nativeWindowHeight - geometry.windowHeight)) *
            dpiScale,
        ),
      );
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
          await activateDesktopE2EApp();
          const deviceProbe = await browser.tauri.execute(async ({ core }) => ({
            presented: await core.invoke('viewport_e2e_present'),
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
    const recoveryProcessId = Number(
      await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')),
    );

    await browser.tauri.execute(async ({ core }, { command }) => core.invoke(command), {
      command: process.platform === 'win32' ? 'viewport_e2e_destroy_device' : 'viewport_e2e_mark_device_lost',
    });
    await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_emit_resume'));
    await browser.pause(1_000);

    let lastRecoveryProbe: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          await activateDesktopE2EApp();
          const deviceProbe = await browser.tauri.execute(async ({ core }) => ({
            presented: await core.invoke('viewport_e2e_present'),
            surface: await core.invoke('viewport_e2e_surface_snapshot'),
            visibility: await core.invoke('viewport_visibility_snapshot'),
          }));
          lastRecoveryProbe = deviceProbe;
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
    } catch (error: unknown) {
      let processAlive = true;
      try {
        process.kill(recoveryProcessId, 0);
      } catch {
        processAlive = false;
      }
      throw new Error(
        `Renderer recovery process ${recoveryProcessId} alive=${String(processAlive)}; last probe: ${JSON.stringify(lastRecoveryProbe)}`,
        { cause: error },
      );
    }
  });
});
