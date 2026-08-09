import { expect } from '@wdio/globals';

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
    expect(benchmark.frameSampleCount).toBeGreaterThan(0);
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
  });
});
