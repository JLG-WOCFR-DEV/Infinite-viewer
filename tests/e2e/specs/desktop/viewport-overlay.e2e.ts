import { expect } from '@wdio/globals';

interface ViewportProbe {
  readonly benchmark: unknown;
  readonly visibility: unknown;
  readonly worker: unknown;
}

describe('Infinite Viewer Windows viewport overlay', () => {
  it('hydrates and renders the three bundled samples through the native pipeline', async () => {
    const app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed({ timeout: 15_000 });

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
  });
});
