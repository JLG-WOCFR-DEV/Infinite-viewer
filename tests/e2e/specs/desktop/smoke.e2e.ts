import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

interface WorkerStatus {
  readonly available: boolean;
  readonly health: string;
  readonly workerGeneration: number;
}

interface BenchmarkSnapshot {
  readonly frameSampleCount: number;
  readonly frameCpuP50Ms: number;
  readonly frameCpuP95Ms: number;
  readonly frameCpuP99Ms: number;
  readonly frameCpuMaxMs: number;
}

interface SearchPage {
  readonly rootId: string;
  readonly query: string;
  readonly offset: number;
  readonly total: number;
  readonly assets: ReadonlyArray<unknown>;
}

interface ScanProgress {
  readonly scanId: string;
  readonly processedCount: number;
  readonly totalCount: number;
  readonly committedCount: number;
  readonly recoveredFromScanId: string | null;
  readonly completed: boolean;
}

function isWorkerStatus(value: unknown): value is WorkerStatus {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'available') === 'boolean' &&
    typeof Reflect.get(value, 'health') === 'string' &&
    typeof Reflect.get(value, 'workerGeneration') === 'number'
  );
}

function isBenchmarkSnapshot(value: unknown): value is BenchmarkSnapshot {
  if (typeof value !== 'object' || value === null) return false;
  return ['frameSampleCount', 'frameCpuP50Ms', 'frameCpuP95Ms', 'frameCpuP99Ms', 'frameCpuMaxMs'].every(
    (key) => typeof Reflect.get(value, key) === 'number',
  );
}

function isSearchPage(value: unknown): value is SearchPage {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'rootId') === 'string' &&
    typeof Reflect.get(value, 'query') === 'string' &&
    typeof Reflect.get(value, 'offset') === 'number' &&
    typeof Reflect.get(value, 'total') === 'number' &&
    Array.isArray(Reflect.get(value, 'assets'))
  );
}

function isScanProgress(value: unknown): value is ScanProgress {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'scanId') === 'string' &&
    typeof Reflect.get(value, 'processedCount') === 'number' &&
    typeof Reflect.get(value, 'totalCount') === 'number' &&
    typeof Reflect.get(value, 'committedCount') === 'number' &&
    (Reflect.get(value, 'recoveredFromScanId') === null ||
      typeof Reflect.get(value, 'recoveredFromScanId') === 'string') &&
    typeof Reflect.get(value, 'completed') === 'boolean'
  );
}

async function writeTinyPngCorpus(root: string, count: number): Promise<void> {
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );
  const batchSize = 256;
  for (let offset = 0; offset < count; offset += batchSize) {
    const end = Math.min(offset + batchSize, count);
    // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded batches avoid opening 10k files concurrently on Windows.
    await Promise.all(
      Array.from({ length: end - offset }, (_, index) => {
        const sequence = offset + index;
        return writeFile(join(root, `image-${sequence.toString().padStart(5, '0')}.png`), png);
      }),
    );
  }
}

async function waitForNativeInstanceCount(expected: number): Promise<unknown> {
  return browser.tauri.execute(async ({ core }, target) => {
    const deadline = Date.now() + 5_000;
    let lastSnapshot: unknown = null;
    while (Date.now() < deadline) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- The native renderer owns the asynchronous React-to-Rust transition.
      lastSnapshot = await core.invoke('viewport_benchmark_snapshot');
      if (Number(Reflect.get(lastSnapshot ?? {}, 'instanceCount')) === target) return lastSnapshot;
      // oxlint-disable-next-line eslint/no-await-in-loop -- A frame-sized backoff observes the renderer without busy-polling.
      await new Promise<void>((resolve) => window.setTimeout(resolve, 16));
    }
    throw new Error(`Timed out waiting for ${target} native instances: ${JSON.stringify(lastSnapshot)}`);
  }, expected);
}

describe('Infinite Viewer native desktop smoke', () => {
  it('boots the Tauri shell and exposes the native viewport boundary', async () => {
    const app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed({ timeout: 15_000 });
    const webviewReadyMs = Number(await app.getAttribute('data-webview-ready-ms'));
    expect(Number.isFinite(webviewReadyMs)).toBe(true);
    expect(webviewReadyMs).toBeLessThan(15_000);
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-viewport"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-status"]')).toBeDisplayed();
    const renderer = $('[data-testid="renderer-backend"]');
    await renderer.waitUntil(async () => (await renderer.getText()) !== 'initializing', {
      timeout: 15_000,
      timeoutMsg: 'native wgpu renderer did not leave the initializing state',
    });
    await expect($('[data-testid="media-worker-health"]')).toBeDisplayed();
    const workerStatus = await browser.tauri.execute(async ({ core }) => core.invoke('media_worker_status'));
    expect(isWorkerStatus(workerStatus)).toBe(true);
    if (!isWorkerStatus(workerStatus)) throw new TypeError('Unexpected media worker status payload');
    expect(workerStatus.available).toBe(true);
    expect(['ready', 'busy']).toContain(workerStatus.health);
    expect(workerStatus.workerGeneration).toBeGreaterThanOrEqual(0);
    const benchmark = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_benchmark_snapshot'),
    );
    expect(isBenchmarkSnapshot(benchmark)).toBe(true);
    if (!isBenchmarkSnapshot(benchmark)) throw new TypeError('Unexpected viewport benchmark payload');
    expect(Number.isSafeInteger(benchmark.frameSampleCount)).toBe(true);
    expect(benchmark.frameSampleCount).toBeGreaterThanOrEqual(0);
    expect(benchmark.frameCpuP50Ms).toBeLessThanOrEqual(benchmark.frameCpuP95Ms);
    expect(benchmark.frameCpuP95Ms).toBeLessThanOrEqual(benchmark.frameCpuP99Ms);
    expect(benchmark.frameCpuP99Ms).toBeLessThanOrEqual(benchmark.frameCpuMaxMs);
  });

  it('restores the most recently completed library after a cold WebView reload', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-reopen-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
      const rootId = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const scannedRootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof scannedRootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        return scannedRootId;
      }, scanRoot);

      await browser.refresh();
      await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');
      const restored = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_open_last_library', { limit: 1 }),
      );
      expect(Reflect.get(restored ?? {}, 'rootId')).toBe(rootId);
      expect(String(Reflect.get(restored ?? {}, 'rootPath'))).toMatch(/^infinite-viewer-e2e-reopen-/);
      const benchmark = await waitForNativeInstanceCount(1);
      expect(Number(Reflect.get(benchmark ?? {}, 'instanceCount'))).toBe(1);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('keeps high-frequency UI actions responsive', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await $('[data-testid="theme-toggle"]').click();
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const restingPaletteButtons = await browser.execute(() => {
      const buttons = document.querySelectorAll('[data-testid="command-palette"] button');
      return [...buttons].map((button) => {
        const style = getComputedStyle(button);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
    });
    expect(restingPaletteButtons.length).toBeGreaterThan(5);
    expect(restingPaletteButtons.every(({ borderWidth }) => borderWidth === '0px')).toBe(true);
    expect(
      restingPaletteButtons.every(
        ({ backgroundColor }) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    await browser.keys('Escape');
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
  });

  it('keeps native library search root-scoped and paginated', async () => {
    const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-search-'));
    const primaryRoot = join(fixtureRoot, 'primary');
    const secondaryRoot = join(fixtureRoot, 'secondary');
    try {
      await Promise.all([mkdir(primaryRoot), mkdir(secondaryRoot)]);
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(primaryRoot, 'bretagne-alpha.png'), png),
        writeFile(join(primaryRoot, 'bretagne-beta.png'), png),
        writeFile(join(primaryRoot, 'normandie.png'), png),
        writeFile(join(secondaryRoot, 'bretagne-foreign.png'), png),
      ]);

      const result = await browser.tauri.execute(
        async ({ core }, roots) => {
          const scan = async (path: string) => {
            const internals = Reflect.get(window, '__TAURI_INTERNALS__');
            const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
            if (typeof transformCallback !== 'function') {
              throw new TypeError('Tauri callback API is unavailable');
            }
            const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
            if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
            const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
            const response = await core.invoke('library_scan_folder', {
              folderGrantId,
              scanId: crypto.randomUUID(),
              onProgress: `__CHANNEL__:${callbackId}`,
            });
            const rootId = Reflect.get(response ?? {}, 'rootId');
            if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
            return rootId;
          };

          const primaryRootId = await scan(roots.primary);
          const secondaryRootId = await scan(roots.secondary);
          const search = (rootId: string, offset: number, limit: number) =>
            core.invoke('library_search_assets', { rootId, query: 'bretagne', offset, limit });
          return {
            primaryRootId,
            secondaryRootId,
            primaryFirst: await search(primaryRootId, 0, 1),
            primarySecond: await search(primaryRootId, 1, 1),
            primaryBeyond: await search(primaryRootId, 20, 10),
            secondary: await search(secondaryRootId, 0, 20),
          };
        },
        { primary: primaryRoot, secondary: secondaryRoot },
      );

      expect(result.primaryRootId).not.toBe(result.secondaryRootId);
      for (const page of [
        result.primaryFirst,
        result.primarySecond,
        result.primaryBeyond,
        result.secondary,
      ]) {
        expect(isSearchPage(page)).toBe(true);
      }
      if (
        !isSearchPage(result.primaryFirst) ||
        !isSearchPage(result.primarySecond) ||
        !isSearchPage(result.primaryBeyond) ||
        !isSearchPage(result.secondary)
      ) {
        throw new TypeError('Unexpected library search payload');
      }
      expect(result.primaryFirst).toMatchObject({
        rootId: result.primaryRootId,
        query: 'bretagne',
        offset: 0,
        total: 2,
      });
      expect(result.primarySecond).toMatchObject({
        rootId: result.primaryRootId,
        query: 'bretagne',
        offset: 1,
        total: 2,
      });
      expect(result.primaryFirst.assets).toHaveLength(1);
      expect(result.primarySecond.assets).toHaveLength(1);
      expect(result.primaryBeyond.assets).toEqual([]);
      const primaryNames = [...result.primaryFirst.assets, ...result.primarySecond.assets].map((asset) =>
        Reflect.get(asset ?? {}, 'fileName'),
      );
      expect(primaryNames).toEqual(['bretagne-alpha.png', 'bretagne-beta.png']);
      expect(result.secondary).toMatchObject({
        rootId: result.secondaryRootId,
        query: 'bretagne',
        offset: 0,
        total: 1,
      });
      expect(result.secondary.assets).toHaveLength(1);
      expect(Reflect.get(result.secondary.assets[0] ?? {}, 'fileName')).toBe('bretagne-foreign.png');
    } finally {
      await rm(fixtureRoot, { recursive: true, force: true });
    }
  });

  it('persists focused classification shortcuts and inspector geometry through the native catalogue', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-classification-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Browse did not return the classification fixture');
        }
        return { assets, rootId, total: Reflect.get(page ?? {}, 'total') };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          Reflect.apply(hydrateLibrary, bridge, [payload]);
        },
        { ...scan, rootPath: scanRoot },
      );

      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');
      await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
      await browser.execute(() => {
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
        surface.focus();
      });
      await browser.keys('5');
      await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
      await browser.keys('f');
      await expect($('[data-testid="inspector-favorite"]')).toHaveAttribute('aria-pressed', 'true');
      await browser.keys('6');
      await expect($('[data-testid="inspector-label-red"]')).toHaveAttribute('aria-pressed', 'true');
      await $('[data-testid="geometry-rotate-right"]').click();
      await expect($('[data-testid="inspector-rotation-value"]')).toHaveText('90°');
      await $('[data-testid="geometry-crop-free"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
      await $('[data-testid="geometry-crop-apply"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).not.toExist();

      const persisted = await browser.tauri.execute(async ({ core }, rootId) => {
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Persisted classification fixture is unavailable');
        }
        return assets[0];
      }, scan.rootId);
      expect(persisted).toMatchObject({
        rating: 5,
        favorite: true,
        label: 'red',
        quarterTurns: 1,
        straightenDegrees: 0,
        geometryRevision: 2,
        crop: { x: 0, y: 0, width: 1, height: 1 },
      });
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('filters combined classifications through the native catalogue and sidebar', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-filters-'));
    try {
      const samples = ['01-horizon.png', '02-portrait.png', '03-grid.png'] as const;
      await Promise.all(
        samples.map(async (name) => {
          const source = new URL(
            `../../../../apps/desktop/src-tauri/resources/sample-library/${name}`,
            import.meta.url,
          );
          await writeFile(join(scanRoot, name), await readFile(source));
        }),
      );
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const initialPage = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 3 });
        const initialAssets = Reflect.get(initialPage ?? {}, 'assets');
        if (!Array.isArray(initialAssets) || initialAssets.length !== 3) {
          throw new TypeError('Browse did not return the filter fixtures');
        }
        const classificationByName = new Map([
          ['01-horizon.png', { rating: 5, favorite: true, label: 'red' }],
          ['02-portrait.png', { rating: 4, favorite: true, label: 'yellow' }],
          ['03-grid.png', { rating: 5, favorite: false, label: 'red' }],
        ]);
        const assets = initialAssets.map((asset) => {
          const fileName = Reflect.get(asset ?? {}, 'fileName');
          const assetId = Reflect.get(asset ?? {}, 'assetId');
          const classification = classificationByName.get(String(fileName));
          if (typeof assetId !== 'string' || !classification) {
            throw new TypeError('Filter fixture identity is invalid');
          }
          return { assetId, ...classification };
        });
        await core.invoke('library_update_classifications', { payload: { assets } });
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 3 });
        return { page, rootId };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const assets = Reflect.get(payload.page ?? {}, 'assets');
          const total = Reflect.get(payload.page ?? {}, 'total');
          const offset = Reflect.get(payload.page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            { rootId: payload.rootId, rootPath: payload.rootPath, total, offset, assets },
          ]);
        },
        { ...scan, rootPath: scanRoot },
      );

      await expect($('[data-testid="filter-result"]')).toHaveText('3/3');
      await $('[data-testid="filter-rating-4"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('3');
      await $('[data-testid="filter-favorite"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      await $('[data-testid="filter-label-red"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await expect($('[data-testid="filter-result"]')).toHaveText('1/3');
      await expect($('[data-testid="inspector-name"]')).toHaveText('01-horizon.png');

      const filtered = await browser.tauri.execute(async ({ core }, rootId) => {
        return core.invoke('library_browse_filtered_page', {
          rootId,
          filter: { minimumRating: 4, favoriteOnly: true, label: 'red' },
          offset: 0,
          limit: 3,
        });
      }, scan.rootId);
      expect(Reflect.get(filtered ?? {}, 'total')).toBe(1);
      const filteredAssets = Reflect.get(filtered ?? {}, 'assets');
      expect(filteredAssets).toHaveLength(1);
      expect(Reflect.get(filteredAssets?.[0] ?? {}, 'layoutIndex')).toBe(0);

      await $('[data-testid="filter-clear"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('3');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('streams bounded scan progress through the native channel', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-scan-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all(
        Array.from({ length: 257 }, (_, index) =>
          writeFile(join(scanRoot, `fixture-${index.toString().padStart(3, '0')}.png`), png),
        ),
      );
      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const messages: Array<unknown> = [];
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(
          Reflect.apply(transformCallback, internals, [
            (rawMessage: unknown) => {
              if (typeof rawMessage !== 'object' || rawMessage === null || !('message' in rawMessage)) return;
              messages.push(Reflect.get(rawMessage, 'message'));
            },
          ]),
        );
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        const page =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        return { messages, page, result, scanId };
      }, scanRoot);

      expect(outcome.messages.length).toBeGreaterThanOrEqual(2);
      expect(outcome.messages.every(isScanProgress)).toBe(true);
      const progress = outcome.messages.filter(isScanProgress);
      expect(progress.every(({ scanId }) => scanId === outcome.scanId)).toBe(true);
      expect(progress.every(({ recoveredFromScanId }) => recoveredFromScanId === null)).toBe(true);
      expect(progress.every(({ processedCount, totalCount }) => processedCount <= totalCount)).toBe(true);
      expect(
        progress.every(
          (snapshot, index) =>
            index === 0 ||
            (snapshot.processedCount >= (progress[index - 1]?.processedCount ?? 0) &&
              snapshot.committedCount >= (progress[index - 1]?.committedCount ?? 0)),
        ),
      ).toBe(true);
      expect(progress.some(({ processedCount, completed }) => processedCount > 0 && !completed)).toBe(true);
      expect(progress.at(-1)?.completed).toBe(true);
      expect(progress.at(-1)?.committedCount).toBe(257);
      expect(Reflect.get(outcome.result ?? {}, 'discoveredCount')).toBe(257);
      expect(Reflect.get(outcome.result ?? {}, 'scanId')).toBe(outcome.scanId);
      expect(Reflect.get(outcome.page ?? {}, 'total')).toBe(257);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('cancels an active native scan and retries without stale lease state', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-cancel-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all(
        Array.from({ length: 257 }, (_, index) =>
          writeFile(join(scanRoot, `fixture-${index.toString().padStart(3, '0')}.png`), png),
        ),
      );
      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const retryScanId = crypto.randomUUID();
        let firstBatchReached: (() => void) | null = null;
        const firstBatch = new Promise<void>((resolve) => {
          firstBatchReached = resolve;
        });
        const messages: Array<unknown> = [];
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(
          Reflect.apply(transformCallback, internals, [
            (rawMessage: unknown) => {
              if (typeof rawMessage !== 'object' || rawMessage === null || !('message' in rawMessage)) return;
              const message = Reflect.get(rawMessage, 'message');
              messages.push(message);
              if (
                typeof message === 'object' &&
                message !== null &&
                Reflect.get(message, 'scanId') === scanId &&
                Number(Reflect.get(message, 'committedCount')) > 0 &&
                Reflect.get(message, 'completed') === false
              ) {
                firstBatchReached?.();
              }
            },
          ]),
        );
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');

        await core.invoke('library_e2e_arm_scan_pause', { scanId });
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scan = core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        await firstBatch;
        const cancelAccepted = await core.invoke('library_cancel_scan', { scanId });
        const pauseReleased = await core.invoke('library_e2e_release_scan_pause', { scanId });
        let scanError: string | null = null;
        try {
          await scan;
        } catch (error: unknown) {
          scanError = String(error);
        } finally {
          await core.invoke('library_e2e_release_scan_pause', { scanId });
        }

        const firstProgress = messages.find(
          (message) =>
            typeof message === 'object' && message !== null && Reflect.get(message, 'scanId') === scanId,
        );
        const rootId = Reflect.get(firstProgress ?? {}, 'rootId');
        const cancelledPage =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        const retryFolderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const retryResult = await core.invoke('library_scan_folder', {
          folderGrantId: retryFolderGrantId,
          scanId: retryScanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const retryPage =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        return {
          cancelAccepted,
          cancelledPage,
          pauseReleased,
          retryPage,
          retryResult,
          scanError,
          scanId,
          retryScanId,
        };
      }, scanRoot);

      expect(outcome.cancelAccepted).toBe(true);
      expect(outcome.pauseReleased).toBe(true);
      expect(outcome.scanError).toContain('cancelled');
      expect(Reflect.get(outcome.cancelledPage ?? {}, 'total')).toBe(0);
      expect(Reflect.get(outcome.retryResult ?? {}, 'scanId')).toBe(outcome.retryScanId);
      expect(Reflect.get(outcome.retryResult ?? {}, 'discoveredCount')).toBe(257);
      expect(Reflect.get(outcome.retryPage ?? {}, 'total')).toBe(257);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('restores a returned file with its native identity and metadata', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-returned-'));
    const holdingRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-held-'));
    const sourcePath = join(scanRoot, 'keep.png');
    const heldPath = join(holdingRoot, 'keep.png');
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(sourcePath, png);
      const first = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Initial scan did not return exactly one asset');
        }
        const assetId = Reflect.get(assets[0] ?? {}, 'assetId');
        const locationKey = Reflect.get(assets[0] ?? {}, 'locationKey');
        if (typeof assetId !== 'string' || typeof locationKey !== 'string') {
          throw new TypeError('Initial asset identity is malformed');
        }
        await core.invoke('library_update_classification', {
          payload: { assetId, rating: 5, favorite: true, label: 'red' },
        });
        await core.invoke('library_set_asset_note', {
          payload: { assetId, note: 'Persiste après retour' },
        });
        await core.invoke('library_rotate_asset', {
          payload: { assetId, direction: 'clockwise' },
        });
        return { assetId, locationKey, rootId };
      }, scanRoot);

      await rename(sourcePath, heldPath);
      const missing = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const page = await core.invoke('library_browse_page', {
            rootId: payload.rootId,
            offset: 0,
            limit: 10,
          });
          return { page, result };
        },
        { path: scanRoot, rootId: first.rootId },
      );
      expect(Reflect.get(missing.result ?? {}, 'rootId')).toBe(first.rootId);
      expect(Reflect.get(missing.result ?? {}, 'discoveredCount')).toBe(0);
      expect(Reflect.get(missing.page ?? {}, 'total')).toBe(0);

      await rename(heldPath, sourcePath);
      const returned = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const page = await core.invoke('library_browse_page', {
            rootId: payload.rootId,
            offset: 0,
            limit: 10,
          });
          const note = await core.invoke('library_read_asset_note', { assetId: payload.assetId });
          return { note, page, result };
        },
        { assetId: first.assetId, path: scanRoot, rootId: first.rootId },
      );
      expect(Reflect.get(returned.result ?? {}, 'rootId')).toBe(first.rootId);
      expect(Reflect.get(returned.page ?? {}, 'total')).toBe(1);
      const returnedAssets = Reflect.get(returned.page ?? {}, 'assets');
      expect(Array.isArray(returnedAssets)).toBe(true);
      if (!Array.isArray(returnedAssets)) throw new TypeError('Returned browse page is malformed');
      const asset = returnedAssets[0];
      expect(Reflect.get(asset ?? {}, 'assetId')).toBe(first.assetId);
      expect(Reflect.get(asset ?? {}, 'locationKey')).toBe(first.locationKey);
      expect(Reflect.get(asset ?? {}, 'rating')).toBe(5);
      expect(Reflect.get(asset ?? {}, 'favorite')).toBe(true);
      expect(Reflect.get(asset ?? {}, 'label')).toBe('red');
      expect(Reflect.get(asset ?? {}, 'missing')).toBe(false);
      expect(Reflect.get(asset ?? {}, 'quarterTurns')).toBe(1);
      expect(Reflect.get(returned.note ?? {}, 'note')).toBe('Persiste après retour');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
      await rm(holdingRoot, { recursive: true, force: true });
    }
  });

  it('automatically reconciles supported Windows watcher changes', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-watcher-'));
    const firstPath = join(scanRoot, 'first.png');
    const secondPath = join(scanRoot, 'second.png');
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(firstPath, png);
      const initial = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      const initialAssets = Reflect.get(initial.page ?? {}, 'assets');
      if (!Array.isArray(initialAssets) || initialAssets.length !== 1) {
        throw new TypeError('Initial watcher fixture did not return exactly one asset');
      }
      const firstAssetId = Reflect.get(initialAssets[0] ?? {}, 'assetId');

      await writeFile(secondPath, png);
      const added = await browser.tauri.execute(async ({ core }, rootId) => {
        const deadline = Date.now() + 10_000;
        let page: unknown = null;
        while (Date.now() < deadline) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the asynchronous native watcher boundary with a bounded deadline.
          page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
          if (Reflect.get(page ?? {}, 'total') === 2) return page;
          // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the watcher debounce expires.
          await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
        }
        throw new Error(`Watcher did not add the image: ${JSON.stringify(page)}`);
      }, initial.rootId);
      const addedAssets = Reflect.get(added ?? {}, 'assets');
      expect(Array.isArray(addedAssets)).toBe(true);
      if (!Array.isArray(addedAssets)) throw new TypeError('Added watcher page is malformed');
      expect(
        addedAssets
          .map((asset) => String(Reflect.get(asset ?? {}, 'fileName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['first.png', 'second.png']);

      await rm(secondPath);
      const removed = await browser.tauri.execute(
        async ({ core }, payload) => {
          const deadline = Date.now() + 10_000;
          let page: unknown = null;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the asynchronous native watcher boundary with a bounded deadline.
            page = await core.invoke('library_browse_page', {
              rootId: payload.rootId,
              offset: 0,
              limit: 10,
            });
            if (Reflect.get(page ?? {}, 'total') === 1) return page;
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the watcher debounce expires.
            await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
          }
          throw new Error(`Watcher did not remove the image: ${JSON.stringify(page)}`);
        },
        { rootId: initial.rootId },
      );
      const removedAssets = Reflect.get(removed ?? {}, 'assets');
      expect(Array.isArray(removedAssets)).toBe(true);
      if (!Array.isArray(removedAssets)) throw new TypeError('Removed watcher page is malformed');
      expect(removedAssets).toHaveLength(1);
      expect(Reflect.get(removedAssets[0] ?? {}, 'assetId')).toBe(firstAssetId);
      expect(Reflect.get(removedAssets[0] ?? {}, 'fileName')).toBe('first.png');

      await browser.tauri.execute(async ({ core }, rootId) => {
        await core.invoke('library_e2e_inject_watch_overflow', { rootId });
      }, initial.rootId);
      const overflow = await browser.tauri.execute(async ({ core }, rootId) => {
        const deadline = Date.now() + 10_000;
        let snapshot: unknown = null;
        while (Date.now() < deadline) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the feature-gated native rescan diagnostic with a bounded deadline.
          snapshot = await core.invoke('library_e2e_watch_snapshot');
          if (
            Reflect.get(snapshot ?? {}, 'rootId') === rootId &&
            Reflect.get(snapshot ?? {}, 'overflowRescan') === true &&
            Reflect.get(snapshot ?? {}, 'error') === null
          ) {
            return snapshot;
          }
          // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the full rescan finishes.
          await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
        }
        throw new Error(`Watcher overflow did not finish its full rescan: ${JSON.stringify(snapshot)}`);
      }, initial.rootId);
      expect(Reflect.get(overflow ?? {}, 'changedPathCount')).toBe(0);
      expect(Reflect.get(overflow ?? {}, 'discoveredCount')).toBe(1);
      expect(Reflect.get(overflow ?? {}, 'removedLocationCount')).toBe(0);
      expect(Number(Reflect.get(overflow ?? {}, 'snapshotRevision'))).toBeGreaterThan(0);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('rejects corrupt and stale previews, restarts explicitly, and preserves source bytes', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-corrupt-preview-'));
    const corruptPath = join(scanRoot, 'corrupt.png');
    try {
      const validPng = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      const corruptPng = Buffer.from(validPng.subarray(0, validPng.length - 12));
      await Promise.all([
        writeFile(join(scanRoot, 'valid.png'), validPng),
        writeFile(join(scanRoot, 'replacement.png'), validPng),
        writeFile(corruptPath, corruptPng),
      ]);

      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        // oxlint-disable-next-line unicorn/consistent-function-scoping -- Tauri serializes this closure into the WebView; helpers must remain self-contained.
        const delay = (milliseconds: number) =>
          new Promise<void>((resolve) => {
            window.setTimeout(resolve, milliseconds);
          });
        const eventForJob = async (jobId: string, expectedType: 'jobFailed' | 'jobFinished') => {
          const deadline = Date.now() + 10_000;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling observes the test-only non-consuming outcome mirror.
            const jobOutcome = await core.invoke('media_worker_e2e_job_outcome', { jobId });
            if (typeof jobOutcome === 'object' && jobOutcome !== null) {
              const expectedOutcome = expectedType === 'jobFailed' ? 'failed' : 'finished';
              if (Reflect.get(jobOutcome, 'type') === expectedOutcome) return jobOutcome;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short backoff avoids busy-polling the worker process.
            await delay(25);
          }
          throw new Error(`Timed out waiting for ${expectedType}`);
        };
        const waitUntilReady = async () => {
          const deadline = Date.now() + 10_000;
          let lastStatus: unknown = null;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Worker readiness is an asynchronous process boundary with a fixed deadline.
            const status = await core.invoke('media_worker_status');
            lastStatus = status;
            if (
              typeof status === 'object' &&
              status !== null &&
              Reflect.get(status, 'available') === true &&
              ['ready', 'busy'].includes(String(Reflect.get(status, 'health')))
            ) {
              return status;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short backoff avoids busy-polling the supervisor.
            await delay(25);
          }
          throw new Error(`Timed out waiting for the media worker: ${JSON.stringify(lastStatus)}`);
        };

        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scanResult = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(scanResult ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets)) throw new TypeError('Browse did not return assets');
        const corrupt = assets.find((asset) => Reflect.get(asset ?? {}, 'fileName') === 'corrupt.png');
        const valid = assets.find((asset) => Reflect.get(asset ?? {}, 'fileName') === 'valid.png');
        const replacement = assets.find(
          (asset) => Reflect.get(asset ?? {}, 'fileName') === 'replacement.png',
        );
        if (!corrupt || !valid || !replacement) throw new TypeError('Preview fixtures were not indexed');

        await core.invoke('media_worker_poll_events', { maxEvents: 256 });
        const before = await waitUntilReady();
        const corruptJobId = await core.invoke('media_worker_submit_preview', {
          assetId: Reflect.get(corrupt, 'assetId'),
          locationKey: Reflect.get(corrupt, 'locationKey'),
          geometryRevision: Reflect.get(corrupt, 'geometryRevision'),
          maxEdge: 160,
          priority: 'visible',
        });
        if (typeof corruptJobId !== 'string') throw new TypeError('Corrupt preview job id is invalid');
        const failure = await eventForJob(corruptJobId, 'jobFailed');

        const restarting = await core.invoke('media_worker_restart');
        const after = await waitUntilReady();
        const validJobId = await core.invoke('media_worker_submit_preview', {
          assetId: Reflect.get(valid, 'assetId'),
          locationKey: Reflect.get(valid, 'locationKey'),
          geometryRevision: Reflect.get(valid, 'geometryRevision'),
          maxEdge: 160,
          priority: 'visible',
        });
        if (typeof validJobId !== 'string') throw new TypeError('Valid preview job id is invalid');
        const finished = await eventForJob(validJobId, 'jobFinished');
        const leaseId = Reflect.get(
          Reflect.get(Reflect.get(finished, 'result') ?? {}, 'lease') ?? {},
          'leaseId',
        );
        if (typeof leaseId === 'string') await core.invoke('media_worker_release_lease', { leaseId });
        const staleRejected = await core.invoke('media_worker_e2e_reject_stale_preview', {
          assetId: Reflect.get(valid, 'assetId'),
          locationKey: Reflect.get(valid, 'locationKey'),
          replacementAssetId: Reflect.get(replacement, 'assetId'),
          replacementLocationKey: Reflect.get(replacement, 'locationKey'),
          geometryRevision: Reflect.get(valid, 'geometryRevision'),
        });

        if (typeof restarting !== 'object' || restarting === null) {
          throw new TypeError('Restart status payload is invalid');
        }
        return {
          afterGeneration: Number(Reflect.get(after, 'workerGeneration')),
          beforeGeneration: Number(Reflect.get(before, 'workerGeneration')),
          beforeRestartCount: Number(Reflect.get(before, 'restartCount')),
          failureCode: Reflect.get(failure, 'code'),
          failureRetryable: Reflect.get(failure, 'retryable'),
          finishedType: Reflect.get(finished, 'type'),
          restartingRestartCount: Number(Reflect.get(restarting, 'restartCount')),
          staleRejected,
        };
      }, scanRoot);

      expect(outcome.failureCode).toBe('decodeFailed');
      expect(outcome.failureRetryable).toBe(false);
      expect(outcome.finishedType).toBe('finished');
      expect(outcome.restartingRestartCount).toBeGreaterThan(outcome.beforeRestartCount);
      expect(outcome.afterGeneration).toBeGreaterThan(outcome.beforeGeneration);
      expect(outcome.staleRejected).toBe(true);
      expect(await readFile(corruptPath)).toEqual(corruptPng);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('previews, executes, and refreshes a native batch rename through the real inspector UI', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await $('[data-testid="command-palette-trigger"]').click();
      await $('[data-testid="command-select-all"]').click();
      await $('[data-testid="rename-open"]').click();
      await expect($('[data-testid="rename-panel"]')).toHaveText(
        expect.stringContaining('Renommer 2 images'),
      );
      const template = $('[data-testid="rename-template"]');
      await template.setValue('renamed-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);

      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['renamed-01.png', 'renamed-02.png']);

      const undoPreview = $('[data-testid="rename-undo-preview"]');
      await expect(undoPreview).toBeEnabled();
      await undoPreview.click();
      await expect($('[data-testid="rename-panel"]')).toHaveText(
        expect.stringContaining('Aperçu du rétablissement'),
      );
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await expect($('[data-testid="rename-preview-list"]')).toHaveText(
        expect.stringContaining('before-a.png'),
      );
      expect((await readdir(scanRoot)).toSorted()).toEqual(['renamed-01.png', 'renamed-02.png']);

      const undoConfirm = $('[data-testid="rename-undo-confirm"]');
      await expect(undoConfirm).toBeDisplayed();
      await undoConfirm.click();
      await $('[data-testid="rename-undo-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);
      await $('[data-testid="rename-close"]').click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('before-a.png');

      const refreshed = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 }),
        scan.rootId,
      );
      const beforeAssets = Reflect.get(scan.page ?? {}, 'assets');
      const afterAssets = Reflect.get(refreshed ?? {}, 'assets');
      expect(Array.isArray(beforeAssets)).toBe(true);
      expect(Array.isArray(afterAssets)).toBe(true);
      if (!Array.isArray(beforeAssets) || !Array.isArray(afterAssets)) {
        throw new TypeError('Browse assets are unavailable');
      }
      expect(afterAssets.map((asset) => Reflect.get(asset ?? {}, 'fileName'))).toEqual([
        'before-a.png',
        'before-b.png',
      ]);
      const afterLocationKeys = afterAssets
        .map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')))
        .toSorted((left, right) => left.localeCompare(right));
      const beforeLocationKeys = beforeAssets
        .map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')))
        .toSorted((left, right) => left.localeCompare(right));
      expect(afterLocationKeys).toEqual(beforeLocationKeys);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('resumes an interrupted native rename from the inspector history action', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-resume-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await $('[data-testid="command-palette-trigger"]').click();
      await $('[data-testid="command-select-all"]').click();
      await $('[data-testid="rename-open"]').click();
      const template = $('[data-testid="rename-template"]');
      await template.setValue('resumed-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-error"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);
      const interrupted = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('rename_operations_list', { payload: { rootId, limit: 25 } }),
        scan.rootId,
      );
      const operations = Reflect.get(interrupted ?? {}, 'operations');
      expect(Array.isArray(operations)).toBe(true);
      if (!Array.isArray(operations)) throw new TypeError('Rename history is unavailable');
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).toContain(
        'resume',
      );
      const resumeOperation = operations.find(
        (operation) => Reflect.get(operation ?? {}, 'availableAction') === 'resume',
      );
      const interruptedOperationId = Reflect.get(resumeOperation ?? {}, 'operationId');
      if (typeof interruptedOperationId !== 'string') {
        throw new TypeError('Interrupted rename operation identifier is unavailable');
      }
      const report = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('rename_operation_report', { payload }),
        { rootId: scan.rootId, operationId: interruptedOperationId },
      );
      expect(Reflect.get(report ?? {}, 'entryCount')).toBe(2);
      const reportEntries = Reflect.get(report ?? {}, 'entries');
      expect(Array.isArray(reportEntries)).toBe(true);
      if (!Array.isArray(reportEntries)) throw new TypeError('Native rename report is malformed');
      expect(
        reportEntries
          .map((entry) => String(Reflect.get(entry ?? {}, 'sourceName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['before-a.png', 'before-b.png']);
      expect(
        reportEntries
          .map((entry) => String(Reflect.get(entry ?? {}, 'targetName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['resumed-01.png', 'resumed-02.png']);
      const encodedReport = JSON.stringify(report).toLowerCase();
      for (const forbidden of ['path', 'fingerprint', 'failure', 'planhash', 'analysishash', '.iv-stage']) {
        expect(encodedReport).not.toContain(forbidden);
      }

      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="rename-history-resume"]').waitForDisplayed({ timeout: 15_000 });
      await $('[data-testid="rename-history-resume"]').click();
      await $('[data-testid="rename-report-count"]').waitForDisplayed({ timeout: 15_000 });
      await expect($$('[data-testid="rename-report-row"]')).toBeElementsArrayOfSize(2);
      await $('[data-testid="rename-resume-confirm"]').click();
      await $('[data-testid="rename-resume-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['resumed-01.png', 'resumed-02.png']);
      await $('[data-testid="rename-close"]').click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('resumed-01.png');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('indexes ten thousand images and keeps Grid to Focus native state bounded', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-10k-'));
    try {
      await writeTinyPngCorpus(scanRoot, 10_000);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const startedAt = performance.now();
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scanResult = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const scanElapsedMs = performance.now() - startedAt;
        const rootId = Reflect.get(scanResult ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');

        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 512 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 512) {
          throw new TypeError('Browse did not return the bounded 512-asset window');
        }
        return {
          assets,
          discoveredCount: Reflect.get(scanResult ?? {}, 'discoveredCount'),
          pageAssetCount: assets.length,
          pageTotal: Reflect.get(page ?? {}, 'total'),
          rootId,
          scanElapsedMs,
        };
      }, scanRoot);

      const active = scan.assets.at(-1);
      if (!active) throw new TypeError('Focus asset is unavailable');
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: payload.total,
              offset: 0,
              assets: payload.assets,
              issues: [],
            },
          ]);
          Reflect.apply(selectLocation, bridge, [payload.activeLocationKey]);
        },
        {
          activeLocationKey: String(Reflect.get(active ?? {}, 'locationKey')),
          assets: scan.assets,
          rootId: scan.rootId,
          rootPath: scanRoot,
          total: scan.pageTotal,
        },
      );

      const app = $('[data-testid="atlas-app"]');
      const gridStartedAt = performance.now();
      await $('[data-testid="layout-grid"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      const grid = await waitForNativeInstanceCount(512);
      const gridElapsedMs = performance.now() - gridStartedAt;
      const { gridVisibility, gridWindow } = await browser.tauri.execute(async ({ core }) => ({
        gridVisibility: await core.invoke('viewport_visibility_snapshot'),
        gridWindow: await core.invoke('viewport_page_window', { pageSize: 512, maxPages: 2 }),
      }));

      const focusStartedAt = performance.now();
      await $('[data-testid="layout-focus"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'focus');
      await waitForNativeInstanceCount(1);
      await $('button[aria-label="Image suivante"]').click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00512.png');
      const focus = await waitForNativeInstanceCount(1);
      const focusElapsedMs = performance.now() - focusStartedAt;
      const { accessibility, benchmark } = await browser.tauri.execute(async ({ core }) => ({
        accessibility: await core.invoke('viewport_accessibility_snapshot'),
        benchmark: await core.invoke('viewport_benchmark_snapshot'),
      }));

      const outcome = {
        accessibility,
        benchmark,
        discoveredCount: scan.discoveredCount,
        focus,
        focusElapsedMs,
        grid,
        gridElapsedMs,
        gridVisibility,
        gridWindow,
        pageAssetCount: scan.pageAssetCount,
        pageTotal: scan.pageTotal,
        scanElapsedMs: scan.scanElapsedMs,
      };

      expect(outcome.discoveredCount).toBe(10_000);
      expect(outcome.pageTotal).toBe(10_000);
      expect(outcome.pageAssetCount).toBe(512);
      expect(Reflect.get(outcome.gridWindow ?? {}, 'total')).toBe(10_000);
      expect(Reflect.get(outcome.gridWindow ?? {}, 'virtualized')).toBe(true);
      expect(Number(Reflect.get(outcome.gridWindow ?? {}, 'limit'))).toBeLessThanOrEqual(1024);
      expect(Array.isArray(Reflect.get(outcome.gridVisibility ?? {}, 'visibleItemIds'))).toBe(true);
      expect(Number(Reflect.get(outcome.grid ?? {}, 'instanceCount'))).toBe(512);
      expect(Number(Reflect.get(outcome.focus ?? {}, 'instanceCount'))).toBe(1);
      expect(Reflect.get(outcome.accessibility ?? {}, 'totalAssets')).toBe(10_000);
      const nodes = Reflect.get(outcome.accessibility ?? {}, 'nodes');
      expect(Array.isArray(nodes)).toBe(true);
      expect(Array.isArray(nodes) ? nodes.length : Number.POSITIVE_INFINITY).toBeLessThanOrEqual(256);
      expect(Array.isArray(nodes) && nodes.some((node) => Reflect.get(node ?? {}, 'focused') === true)).toBe(
        true,
      );
      expect(Number(Reflect.get(outcome.benchmark ?? {}, 'instanceCount'))).toBe(1);
      const frameP95Ms = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuP95Ms'));
      const frameP99Ms = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuP99Ms'));
      const frameMaxMs = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuMaxMs'));
      expect(frameP95Ms).toBeLessThanOrEqual(frameP99Ms);
      expect(frameP99Ms).toBeLessThanOrEqual(frameMaxMs);
      expect(frameP95Ms).toBeLessThanOrEqual(8.34);
      expect(frameMaxMs).toBeLessThanOrEqual(50);
      expect(outcome.scanElapsedMs).toBeLessThan(30_000);
      expect(outcome.gridElapsedMs).toBeLessThan(5_000);
      expect(outcome.focusElapsedMs).toBeLessThan(5_000);

      await browser.execute(() => {
        const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
        listbox.focus();
      });
      await browser.keys('ArrowRight');
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00513.png');
      let focusedSemantics: unknown = null;
      await browser.waitUntil(
        async () => {
          focusedSemantics = await browser.execute(() => {
            const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
            if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
            const activeDescendant = listbox.getAttribute('aria-activedescendant');
            const option = activeDescendant ? document.getElementById(activeDescendant) : null;
            return {
              activeDescendant,
              activeElementIsListbox: document.activeElement === listbox,
              optionBelongsToListbox: option ? listbox.contains(option) : false,
              optionLabel: option?.getAttribute('aria-label') ?? null,
              positionInSet: option?.getAttribute('aria-posinset') ?? null,
              selected: option?.getAttribute('aria-selected') ?? null,
              setSize: option?.getAttribute('aria-setsize') ?? null,
            };
          });
          return Reflect.get(focusedSemantics ?? {}, 'positionInSet') === '514';
        },
        {
          timeout: 5_000,
          interval: 100,
          timeoutMsg: `Virtual accessibility focus did not follow keyboard navigation: ${JSON.stringify(focusedSemantics)}`,
        },
      );
      expect(Reflect.get(focusedSemantics ?? {}, 'activeElementIsListbox')).toBe(true);
      expect(Reflect.get(focusedSemantics ?? {}, 'optionBelongsToListbox')).toBe(true);
      expect(Reflect.get(focusedSemantics ?? {}, 'optionLabel')).toEqual(
        expect.stringContaining('image-00513.png'),
      );
      expect(Reflect.get(focusedSemantics ?? {}, 'selected')).toBe('true');
      expect(Reflect.get(focusedSemantics ?? {}, 'setSize')).toBe('10000');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('routes one dropped folder through the native grant and rejects every other path set', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-drop-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
      const nestedFolder = join(scanRoot, 'nested');
      const looseFile = join(scanRoot, 'loose.txt');
      await mkdir(nestedFolder);
      await writeFile(looseFile, 'not an image');

      const dropTarget = $('[data-testid="atlas-viewport"]');
      await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_e2e_set_drop_hover', { hovering: true }),
      );
      await expect(dropTarget).toHaveAttribute('data-drop-hover', 'true');
      await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_e2e_set_drop_hover', { hovering: false }),
      );
      await expect(dropTarget).toHaveAttribute('data-drop-hover', 'false');

      const diagnosticToggle = $('[data-testid="diagnostic-console-toggle"]');
      await diagnosticToggle.click();
      const diagnosticClear = $('[data-testid="diagnostic-console-clear"]');
      await diagnosticClear.waitForDisplayed();
      await diagnosticClear.click();
      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [looseFile],
      );
      await expect($('[data-testid="diagnostic-console-log"]')).toHaveText(
        expect.stringContaining('Déposez un dossier, pas des fichiers isolés.'),
      );

      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [scanRoot, nestedFolder],
      );
      await expect($('[data-testid="diagnostic-console-log"]')).toHaveText(
        expect.stringContaining('Déposez un seul dossier à la fois.'),
      );
      await diagnosticToggle.click();
      await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();

      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [scanRoot],
      );
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      expect(await $('body').getText()).not.toContain(scanRoot);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('recovers an interrupted native rename through the desktop startup recovery path', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-restart-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await $('[data-testid="command-palette-trigger"]').click();
      await $('[data-testid="command-select-all"]').click();
      await $('[data-testid="rename-open"]').click();
      await $('[data-testid="rename-template"]').setValue('restarted-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-error"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);

      const recovery = await browser.tauri.execute(async ({ core }) =>
        core.invoke('rename_e2e_run_startup_recovery'),
      );
      expect(Number(Reflect.get(recovery ?? {}, 'recovered'))).toBeGreaterThanOrEqual(1);
      expect((await readdir(scanRoot)).toSorted()).toEqual(['restarted-01.png', 'restarted-02.png']);

      const recovered = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('rename_operations_list', { payload: { rootId, limit: 25 } }),
        scan.rootId,
      );
      const operations = Reflect.get(recovered ?? {}, 'operations');
      expect(Array.isArray(operations)).toBe(true);
      if (!Array.isArray(operations)) throw new TypeError('Rename history is unavailable after restart');
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).toContain(
        'undo',
      );
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).not.toContain(
        'resume',
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('persists an inspector Unicode note through native catalogue IPC', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-note-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(join(scanRoot, 'horizon.png'), png);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      const assets = Reflect.get(scan.page ?? {}, 'assets');
      if (!Array.isArray(assets) || assets.length === 0) throw new TypeError('Scan did not return assets');
      const assetId = String(Reflect.get(assets[0] ?? {}, 'assetId'));
      const note = 'Café d’été 日本語';
      const written = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('library_set_asset_note', { payload }),
        { assetId, note },
      );
      expect(Reflect.get(written ?? {}, 'note')).toBe(note);
      const stored = await browser.tauri.execute(
        async ({ core }, id) => core.invoke('library_read_asset_note', { assetId: id }),
        assetId,
      );
      expect(Reflect.get(stored ?? {}, 'note')).toBe(note);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const pageAssets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(pageAssets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets: pageAssets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      const field = $('[data-testid="inspector-note"]');
      await expect(field).toBeDisplayed();
      await field.waitUntil(async () => (await field.getValue()) === note, {
        timeout: 5_000,
        timeoutMsg: 'inspector did not load the persisted Unicode note',
      });
      await expect($('[data-testid="inspector-note-error"]')).not.toExist();
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });
});
