import { expect } from '@wdio/globals';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

interface WorkerStatus {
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
    expect(workerStatus.health).toBeTruthy();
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
  });

  it('exposes the root-scoped native library-search command', async () => {
    const result = await browser.tauri.execute(async ({ core }) =>
      core.invoke('library_search_assets', {
        rootId: '00000000-0000-0000-0000-000000000000',
        query: 'bretagne',
        offset: 0,
        limit: 20,
      }),
    );
    expect(isSearchPage(result)).toBe(true);
    if (!isSearchPage(result)) throw new TypeError('Unexpected library search payload');
    expect(result.query).toBe('bretagne');
    expect(result.total).toBe(0);
    expect(result.assets).toEqual([]);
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
});
