import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { expect } from '@wdio/globals';

import { parseNvidiaPowerCsv, summarizeGpuPower, type GpuPowerSummary } from '../../gpu-power-observation';

const execFileAsync = promisify(execFile);
const SOAK_DURATION_MS = 60_000;
const GPU_POWER_IDLE_OBSERVATION_MS = 10_000;
const WARMUP_ITERATIONS = 10;
const RESOURCE_SAMPLE_FLOOR = 10;
const WORKING_SET_BUDGET_BYTES = 1_073_741_824;
const WORKING_SET_GROWTH_BUDGET_BYTES = 67_108_864;
const DEDICATED_GPU_BUDGET_BYTES = 671_088_640;
const DEDICATED_GPU_GROWTH_BUDGET_BYTES = 33_554_432;
const LATENCY_BUDGET = {
  p95Us: 250_000,
  p99Us: 500_000,
  maxUs: 1_000_000,
  minimumSamples: 180,
  minimumDurationMs: SOAK_DURATION_MS,
} as const;

interface ResourceSample {
  readonly timestampUnixMs: number;
  readonly processCount: number;
  readonly workingSetBytes: number;
  readonly privateBytes: number;
  readonly dedicatedGpuBytes: number;
}

interface BenchmarkSnapshot {
  readonly frameIndex: number;
  readonly instanceCount: number;
  readonly frameSampleCount: number;
  readonly frameCpuP50Ms: number;
  readonly frameCpuP95Ms: number;
  readonly frameCpuP99Ms: number;
  readonly frameCpuMaxMs: number;
  readonly uploadBytes: number;
}

type GpuPowerObservation =
  | {
      readonly available: false;
      readonly measuredDurationMs: number;
      readonly reason: string;
    }
  | {
      readonly available: true;
      readonly measuredDurationMs: number;
      readonly powerLimitWatts: number;
      readonly summary: GpuPowerSummary;
    };

type NativeViewportInputEvent =
  | { readonly type: 'pointerDown'; readonly x: number; readonly y: number }
  | { readonly type: 'pointerMove'; readonly x: number; readonly y: number; readonly dtMs: number }
  | { readonly type: 'pointerUp' }
  | { readonly type: 'scrollPan'; readonly deltaX: number; readonly deltaY: number }
  | { readonly type: 'zoom'; readonly x: number; readonly y: number; readonly deltaLog2: number };

function isResourceSample(value: unknown): value is ResourceSample {
  return (
    typeof value === 'object' &&
    value !== null &&
    Number.isFinite(Reflect.get(value, 'timestampUnixMs')) &&
    Number.isFinite(Reflect.get(value, 'processCount')) &&
    Number.isFinite(Reflect.get(value, 'workingSetBytes')) &&
    Number.isFinite(Reflect.get(value, 'privateBytes')) &&
    Number.isFinite(Reflect.get(value, 'dedicatedGpuBytes'))
  );
}

function parseJsonLine(line: string): unknown {
  return JSON.parse(line);
}

function numericField(value: unknown, name: string): number {
  const field = Number(Reflect.get(value ?? {}, name));
  if (!Number.isFinite(field)) throw new TypeError(`Benchmark field ${name} is unavailable`);
  return field;
}

async function readBenchmarkSnapshot(): Promise<BenchmarkSnapshot> {
  const value = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_benchmark_snapshot'));
  return {
    frameIndex: numericField(value, 'frameIndex'),
    instanceCount: numericField(value, 'instanceCount'),
    frameSampleCount: numericField(value, 'frameSampleCount'),
    frameCpuP50Ms: numericField(value, 'frameCpuP50Ms'),
    frameCpuP95Ms: numericField(value, 'frameCpuP95Ms'),
    frameCpuP99Ms: numericField(value, 'frameCpuP99Ms'),
    frameCpuMaxMs: numericField(value, 'frameCpuMaxMs'),
    uploadBytes: numericField(value, 'uploadBytes'),
  };
}

async function measureInputToFrame(action: () => Promise<number>, samplesUs: Array<number>): Promise<void> {
  const before = await readBenchmarkSnapshot();
  const started = performance.now();
  const renderedFrameIndex = await action();
  if (renderedFrameIndex <= before.frameIndex) {
    throw new Error(`Native input returned frame ${renderedFrameIndex} after ${before.frameIndex}`);
  }
  samplesUs.push(Math.round((performance.now() - started) * 1_000));
}

async function applyNativeViewportInput(events: ReadonlyArray<NativeViewportInputEvent>): Promise<number> {
  const result = await browser.tauri.execute(async ({ core }, inputEvents) => {
    return core.invoke('viewport_apply_input', { batch: { events: inputEvents } });
  }, events);
  const appliedEvents = numericField(result, 'appliedEvents');
  if (appliedEvents !== events.length) {
    throw new Error(`Native input applied ${appliedEvents} of ${events.length} events`);
  }
  return numericField(Reflect.get(result ?? {}, 'viewport'), 'frameIndex');
}

function startResourceMonitor(rootProcessId: number): {
  readonly stop: () => Promise<Array<ResourceSample>>;
} {
  const script = String.raw`
$ErrorActionPreference = 'Stop'
$rootProcessId = ${rootProcessId}
for ($sampleIndex = 0; $sampleIndex -lt 180; $sampleIndex++) {
  try {
    $rows = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($rootProcessId)
    do {
      $added = $false
      foreach ($row in $rows) {
        if ($ids.Contains([int]$row.ParentProcessId) -and $ids.Add([int]$row.ProcessId)) { $added = $true }
      }
    } while ($added)
    $idArray = @($ids | ForEach-Object { $_ })
    $processes = @(Get-Process -Id $idArray -ErrorAction SilentlyContinue)
    $workingMeasure = $processes | Measure-Object WorkingSet64 -Sum
    $privateMeasure = $processes | Measure-Object PrivateMemorySize64 -Sum
    $working = if ($null -eq $workingMeasure.Sum) { 0 } else { [uint64]$workingMeasure.Sum }
    $private = if ($null -eq $privateMeasure.Sum) { 0 } else { [uint64]$privateMeasure.Sum }
    $dedicated = [uint64]0
    try {
      $gpuSamples = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples
      foreach ($gpuSample in $gpuSamples) {
        if ($gpuSample.InstanceName -match '^pid_(\d+)_') {
          $sampleProcessId = [int]$Matches[1]
          if ($ids.Contains($sampleProcessId)) { $dedicated += [uint64][math]::Max($gpuSample.CookedValue, 0) }
        }
      }
    } catch {}
    [pscustomobject]@{
      timestampUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
      processCount = $processes.Count
      workingSetBytes = $working
      privateBytes = $private
      dedicatedGpuBytes = $dedicated
    } | ConvertTo-Json -Compress
  } catch {}
  Start-Sleep -Milliseconds 1000
}`;
  const monitor = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
  let stdout = '';
  let stderr = '';
  monitor.stdout?.on('data', (chunk: Buffer) => {
    stdout += chunk.toString('utf8');
  });
  monitor.stderr?.on('data', (chunk: Buffer) => {
    stderr += chunk.toString('utf8');
  });

  return {
    stop: async () => {
      if (monitor.exitCode === null) monitor.kill();
      await Promise.race([once(monitor, 'close'), delay(5_000)]);
      const samples = stdout
        .split(/\r?\n/u)
        .filter((line) => line.trim().startsWith('{'))
        .map(parseJsonLine)
        .filter(isResourceSample);
      if (samples.length === 0 && stderr.trim()) throw new Error(`Resource monitor failed: ${stderr.trim()}`);
      return samples;
    },
  };
}

function startNvidiaGpuPowerMonitor(): { readonly stop: () => Promise<GpuPowerObservation> } {
  const startedUnixMs = Date.now();
  const monitor = spawn(
    'nvidia-smi.exe',
    ['--query-gpu=power.draw,power.limit', '--format=csv,noheader,nounits', '--loop-ms=1000'],
    { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true },
  );
  let stdout = '';
  let stderr = '';
  let spawnError = '';
  monitor.stdout?.on('data', (chunk: Buffer) => {
    stdout += chunk.toString('utf8');
  });
  monitor.stderr?.on('data', (chunk: Buffer) => {
    stderr += chunk.toString('utf8');
  });
  monitor.on('error', (error) => {
    spawnError = error.message;
  });

  return {
    stop: async () => {
      if (monitor.exitCode === null && monitor.signalCode === null) monitor.kill();
      await Promise.race([once(monitor, 'close'), delay(5_000)]);
      const measuredDurationMs = Date.now() - startedUnixMs;
      const samples = parseNvidiaPowerCsv(stdout);
      if (samples.length === 0) {
        return {
          available: false,
          measuredDurationMs,
          reason: spawnError || stderr.trim() || 'nvidia-smi returned no finite power samples',
        };
      }
      return {
        available: true,
        measuredDurationMs,
        powerLimitWatts: maximum(samples.map(({ limitWatts }) => limitWatts)),
        summary: summarizeGpuPower(samples),
      };
    },
  };
}

function nearestRank(sortedSamples: ReadonlyArray<number>, percentile: number): number {
  const index = Math.max(Math.ceil(percentile * sortedSamples.length) - 1, 0);
  return sortedSamples[Math.min(index, sortedSamples.length - 1)] ?? 0;
}

function maximum(samples: ReadonlyArray<number>): number {
  return samples.reduce((current, value) => Math.max(current, value), 0);
}

function plateauGrowth(samples: ReadonlyArray<number>): number {
  const midpoint = Math.max(Math.floor(samples.length / 2), 1);
  return Math.max(maximum(samples.slice(midpoint)) - maximum(samples.slice(0, midpoint)), 0);
}

async function hydrateSampleLibrary(): Promise<void> {
  await browser.tauri.execute(async ({ core }) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
    if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
    const internals = Reflect.get(window, '__TAURI_INTERNALS__');
    const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
    if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
    const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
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
    if (!Array.isArray(assets) || typeof total !== 'number') throw new TypeError('Sample page is malformed');
    Reflect.apply(hydrateLibrary, bridge, [
      { rootId, rootPath: 'bundled-samples', total, offset: 0, assets },
    ]);
  });
  await browser.waitUntil(
    async () => {
      const snapshot = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_e2e_surface_snapshot'),
      );
      return numericField(snapshot, 'texturedAssets') === 3;
    },
    { timeout: 30_000, interval: 250, timeoutMsg: 'Workstation fixture did not retain three textures' },
  );
}

describe('Infinite Viewer Windows workstation soak', () => {
  it('keeps native pan and zoom latency, RAM, and VRAM bounded for 60 seconds', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await hydrateSampleLibrary();
    const viewport = $('[data-testid="atlas-viewport"] [role="listbox"]');
    await viewport.waitForDisplayed();
    const rect = await browser.execute(() => {
      const element = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!element) throw new TypeError('Viewport input target is unavailable');
      const bounds = element.getBoundingClientRect();
      return { x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height };
    });
    const centerX = Math.round(rect.width / 2);
    const centerY = Math.round(rect.height / 2);
    const appProcessValue = await browser.tauri.execute(async ({ core }) =>
      core.invoke('app_e2e_process_id'),
    );
    const appProcessId = Number(appProcessValue);
    if (!Number.isInteger(appProcessId) || appProcessId <= 0) {
      throw new TypeError('Tauri application process identifier is invalid');
    }
    for (let warmupIteration = 0; warmupIteration < WARMUP_ITERATIONS; warmupIteration += 1) {
      const direction = warmupIteration % 2 === 0 ? 1 : -1;
      // oxlint-disable-next-line eslint/no-await-in-loop -- Warmup removes first-use allocations from the steady-state growth gate.
      await applyNativeViewportInput([
        { type: 'pointerDown', x: centerX - 80 * direction, y: centerY - 20 },
        { type: 'pointerMove', x: centerX + 80 * direction, y: centerY + 20, dtMs: 32 },
        { type: 'pointerUp' },
        { type: 'scrollPan', deltaX: -24 * direction, deltaY: -72 * direction },
        { type: 'zoom', x: centerX, y: centerY, deltaLog2: -0.12 * direction },
      ]);
    }
    const idleStartedUnixMs = Date.now();
    const idleGpuPowerMonitor = startNvidiaGpuPowerMonitor();
    await delay(GPU_POWER_IDLE_OBSERVATION_MS);
    const idleGpuPower = await idleGpuPowerMonitor.stop();
    const idleEndedUnixMs = Date.now();
    const activeStartedUnixMs = Date.now();
    const resourceMonitor = startResourceMonitor(appProcessId);
    const activeGpuPowerMonitor = idleGpuPower.available ? startNvidiaGpuPowerMonitor() : undefined;
    const initial = await readBenchmarkSnapshot();
    const latencySamplesUs: Array<number> = [];
    const measuredStarted = performance.now();
    let iteration = 0;
    let resourceSamples: Array<ResourceSample> = [];
    let activeGpuPower: GpuPowerObservation | undefined;

    try {
      while (performance.now() - measuredStarted < SOAK_DURATION_MS) {
        const direction = iteration % 2 === 0 ? 1 : -1;
        // oxlint-disable-next-line eslint/no-await-in-loop -- The workstation gate measures sequential semantic input-to-frame samples.
        await measureInputToFrame(async () => {
          return applyNativeViewportInput([
            { type: 'pointerDown', x: centerX - 80 * direction, y: centerY - 20 },
            { type: 'pointerMove', x: centerX + 80 * direction, y: centerY + 20, dtMs: 32 },
            { type: 'pointerUp' },
          ]);
        }, latencySamplesUs);
        // oxlint-disable-next-line eslint/no-await-in-loop -- Scroll-pan remains owned and rendered by the native viewport host.
        await measureInputToFrame(async () => {
          return applyNativeViewportInput([
            { type: 'scrollPan', deltaX: -24 * direction, deltaY: -72 * direction },
          ]);
        }, latencySamplesUs);
        // oxlint-disable-next-line eslint/no-await-in-loop -- Zoom is measured through the same semantic Tauri boundary as production input batches.
        await measureInputToFrame(async () => {
          return applyNativeViewportInput([
            { type: 'zoom', x: centerX, y: centerY, deltaLog2: -0.12 * direction },
          ]);
        }, latencySamplesUs);
        iteration += 1;
      }
    } finally {
      [resourceSamples, activeGpuPower] = await Promise.all([
        resourceMonitor.stop(),
        activeGpuPowerMonitor?.stop() ??
          Promise.resolve({
            available: false as const,
            measuredDurationMs: 0,
            reason: idleGpuPower.available ? 'active GPU power monitor did not start' : idleGpuPower.reason,
          }),
      ]);
    }
    const activeEndedUnixMs = Date.now();

    const measuredDurationMs = performance.now() - measuredStarted;
    const finalSnapshot = await readBenchmarkSnapshot();
    if (resourceSamples.length < RESOURCE_SAMPLE_FLOOR) {
      throw new Error(`Resource monitor returned only ${resourceSamples.length} samples`);
    }
    const sortedLatencyUs = latencySamplesUs.toSorted((left, right) => left - right);
    const p50Us = nearestRank(sortedLatencyUs, 0.5);
    const p95Us = nearestRank(sortedLatencyUs, 0.95);
    const p99Us = nearestRank(sortedLatencyUs, 0.99);
    const maxUs = maximum(sortedLatencyUs);
    const workingSets = resourceSamples.map(({ workingSetBytes }) => workingSetBytes);
    const privateBytes = resourceSamples.map((sample) => sample.privateBytes);
    const dedicatedGpu = resourceSamples.map(({ dedicatedGpuBytes }) => dedicatedGpuBytes);
    const workingSetGrowthBytes = plateauGrowth(workingSets);
    const dedicatedGpuGrowthBytes = plateauGrowth(dedicatedGpu);
    const workingSetPeakBytes = maximum(workingSets);
    const dedicatedGpuPeakBytes = maximum(dedicatedGpu);
    const [shaResult, dirtyResult] = await Promise.all([
      execFileAsync('git', ['rev-parse', 'HEAD']),
      execFileAsync('git', ['status', '--porcelain']),
    ]);
    const gitSha = shaResult.stdout.trim();
    const machine =
      (process.env['INFINITE_VIEWER_BENCH_MACHINE'] ?? process.env['ATLAS_BENCH_MACHINE'])?.trim() ?? '';
    const evidenceValid = gitSha.length === 40 && dirtyResult.stdout.trim() === '' && machine.length > 0;
    const latencyPassed =
      sortedLatencyUs.length >= LATENCY_BUDGET.minimumSamples &&
      measuredDurationMs >= LATENCY_BUDGET.minimumDurationMs &&
      p95Us <= LATENCY_BUDGET.p95Us &&
      p99Us <= LATENCY_BUDGET.p99Us &&
      maxUs <= LATENCY_BUDGET.maxUs;
    const resourcesPassed =
      workingSetPeakBytes <= WORKING_SET_BUDGET_BYTES &&
      workingSetGrowthBytes <= WORKING_SET_GROWTH_BUDGET_BYTES &&
      dedicatedGpuPeakBytes > 0 &&
      dedicatedGpuPeakBytes <= DEDICATED_GPU_BUDGET_BYTES &&
      dedicatedGpuGrowthBytes <= DEDICATED_GPU_GROWTH_BUDGET_BYTES;
    const report = {
      schemaVersion: 1,
      profile: 'workstation',
      machine,
      gitSha,
      generatedAtUnixMs: Date.now(),
      releaseBuild: true,
      evidenceValid,
      targetRefreshHz: 120,
      frameBudgetMs: 1_000 / 120,
      passed: evidenceValid && latencyPassed && resourcesPassed,
      scenarios: [
        {
          name: 'native-pan-zoom-60s',
          sampleCount: sortedLatencyUs.length,
          quantileSampleCount: sortedLatencyUs.length,
          warmupCount: WARMUP_ITERATIONS * 3,
          measuredDurationMs,
          p50Us,
          p95Us,
          p99Us,
          maxUs,
          budget: LATENCY_BUDGET,
          passed: latencyPassed && resourcesPassed,
          details: {
            interactionIterations: iteration,
            inputBoundary: 'tauri-command/viewport_apply_input',
            inputEvents: ['pointerDown/pointerMove/pointerUp', 'scrollPan', 'zoom'],
            osInputCoverage: false,
            initialFrameIndex: initial.frameIndex,
            finalFrameIndex: finalSnapshot.frameIndex,
            rendererFrameSampleCount: finalSnapshot.frameSampleCount,
            rendererFrameCpuP50Ms: finalSnapshot.frameCpuP50Ms,
            rendererFrameCpuP95Ms: finalSnapshot.frameCpuP95Ms,
            rendererFrameCpuP99Ms: finalSnapshot.frameCpuP99Ms,
            rendererFrameCpuMaxMs: finalSnapshot.frameCpuMaxMs,
            uploadBytes: finalSnapshot.uploadBytes,
            resourceSampleCount: resourceSamples.length,
            resourceSamples,
            processCountMaximum: maximum(resourceSamples.map(({ processCount }) => processCount)),
            workingSetPeakBytes,
            workingSetGrowthBytes,
            workingSetBudgetBytes: WORKING_SET_BUDGET_BYTES,
            workingSetGrowthBudgetBytes: WORKING_SET_GROWTH_BUDGET_BYTES,
            privateBytesPeak: maximum(privateBytes),
            dedicatedGpuPeakBytes,
            dedicatedGpuGrowthBytes,
            dedicatedGpuBudgetBytes: DEDICATED_GPU_BUDGET_BYTES,
            dedicatedGpuGrowthBudgetBytes: DEDICATED_GPU_GROWTH_BUDGET_BYTES,
            energyObservationWindows: {
              idle: { startedUnixMs: idleStartedUnixMs, endedUnixMs: idleEndedUnixMs },
              active: { startedUnixMs: activeStartedUnixMs, endedUnixMs: activeEndedUnixMs },
            },
            gpuBoardPowerObservation: {
              source: 'nvidia-smi/power.draw',
              scope: 'system-wide GPU board',
              attribution: 'not attributable to the Infinite Viewer process tree',
              observationOnly: true,
              energyGateClosed: false,
              idle: idleGpuPower,
              active: activeGpuPower,
              p50DeltaWatts:
                idleGpuPower.available && activeGpuPower?.available
                  ? activeGpuPower.summary.p50Watts - idleGpuPower.summary.p50Watts
                  : null,
            },
          },
        },
      ],
    };
    const outputPath =
      process.env['INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT'] ??
      process.env['ATLAS_WORKSTATION_BENCH_OUTPUT'];
    if (!outputPath) {
      throw new TypeError('INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT is unavailable');
    }
    await mkdir(dirname(outputPath), { recursive: true });
    await writeFile(outputPath, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
    expect(report.passed).toBe(true);
  });
});
