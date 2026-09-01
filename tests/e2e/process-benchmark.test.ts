import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { benchmarkPasses, cpuCorePercent, summarizeMicroseconds } from './process-benchmark';

describe('native process benchmark contract', () => {
  it('uses exact nearest-rank quantiles and preserves the maximum', () => {
    const summary = summarizeMicroseconds([100, 500, 200, 400, 300]);
    expect(summary).toEqual({ sampleCount: 5, p50Us: 300, p95Us: 500, p99Us: 500, maxUs: 500 });
  });

  it('fails closed on invalid samples and non-monotonic CPU snapshots', () => {
    expect(() => summarizeMicroseconds([])).toThrow(/finite non-negative/u);
    expect(() => summarizeMicroseconds([1, Number.NaN])).toThrow(/finite non-negative/u);
    expect(() =>
      cpuCorePercent({ timestampUnixMs: 2_000, cpuSeconds: 2 }, { timestampUnixMs: 1_000, cpuSeconds: 1 }),
    ).toThrow(/finite and monotonic/u);
  });

  it('gates sample count, duration and every latency tail', () => {
    const budget = {
      p95Us: 500,
      p99Us: 1_000,
      maxUs: 2_000,
      minimumSamples: 2,
      minimumDurationMs: 100,
    };
    expect(
      benchmarkPasses({ sampleCount: 2, p50Us: 100, p95Us: 400, p99Us: 800, maxUs: 900 }, 100, budget),
    ).toBe(true);
    expect(
      benchmarkPasses({ sampleCount: 2, p50Us: 100, p95Us: 400, p99Us: 800, maxUs: 2_001 }, 100, budget),
    ).toBe(false);
  });

  it('keeps the root and workspace scripts wired to the isolated release config', async () => {
    const repositoryRoot = resolve(import.meta.dirname, '../..');
    const [rootSource, e2eSource, configSource, benchmarkSource, productionSource] = await Promise.all([
      readFile(resolve(repositoryRoot, 'package.json'), 'utf8'),
      readFile(resolve(repositoryRoot, 'tests/e2e/package.json'), 'utf8'),
      readFile(resolve(repositoryRoot, 'tests/e2e/wdio.process-benchmark.conf.ts'), 'utf8'),
      readFile(
        resolve(repositoryRoot, 'tests/e2e/specs/workstation/native-process.workstation.e2e.ts'),
        'utf8',
      ),
      readFile(resolve(repositoryRoot, 'tests/e2e/scripts/run-production-idle-benchmark.mjs'), 'utf8'),
    ]);
    const rootPackage = JSON.parse(rootSource);
    const e2ePackage = JSON.parse(e2eSource);
    expect(rootPackage.scripts['test:e2e:process-benchmark']).toContain('@infinite-viewer/e2e');
    expect(e2ePackage.scripts['test:desktop:process-benchmark']).toContain('wdio.process-benchmark.conf.ts');
    expect(rootPackage.scripts['test:e2e:production-idle']).toContain('@infinite-viewer/e2e');
    expect(rootPackage.scripts['build:production:desktop']).toBe(
      'cargo build --release --locked -p infinite-viewer-media-worker --bin infinite-viewer-media-worker --bin atlas-media-worker && tauri build',
    );
    expect(e2ePackage.scripts['test:desktop:production-idle']).toContain('run-production-idle-benchmark.mjs');
    expect(configSource).toContain('embeddedPort: desktopDriverPort()');
    expect(e2ePackage.scripts['test:desktop:process-benchmark']).toContain(
      'run-wdio-with-ephemeral-port.mjs',
    );
    expect(benchmarkSource).toContain('const IDLE_SETTLE_MS = 10_000');
    expect(benchmarkSource).toContain('const IDLE_DURATION_MS = 30_000');
    expect(benchmarkSource).toContain('const IDLE_RENDERER_FRAME_DELTA_BUDGET = 0');
    expect(benchmarkSource).toContain('idleRendererFrameDelta <= IDLE_RENDERER_FRAME_DELTA_BUDGET');
    expect(benchmarkSource).toContain('$startedUnixMs -ge $rootStartedUnixMs');
    expect(benchmarkSource).toContain('$startedUnixMs -ge $parentStartedUnixMs');
    expect(productionSource).toContain('webdriverAttached: false');
    expect(productionSource).toContain('profileCold: true');
    expect(productionSource).toContain('INFINITE_VIEWER_BENCH_PROFILE_ROOT');
    expect(productionSource).toContain('WEBVIEW2_USER_DATA_FOLDER');
    expect(productionSource).toContain('nativeProfileIsolated: true');
    expect(productionSource).toContain('webviewProfileIsolated: true');
    expect(productionSource).toContain('e2eFeatures: false');
    expect(productionSource).toContain('bundleActive: false');
    expect(productionSource).toContain('const IDLE_SETTLE_MS = 30_000');
    expect(productionSource).toContain('$startedUnixMs -ge $rootStartedUnixMs');
    expect(productionSource).toContain('$startedUnixMs -ge $parentStartedUnixMs');
  });
});
