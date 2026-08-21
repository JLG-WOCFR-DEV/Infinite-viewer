import { execFile } from 'node:child_process';
import { mkdir, stat, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { expect } from '@wdio/globals';

import {
  benchmarkPasses,
  cpuCorePercent,
  summarizeMicroseconds,
  type BenchmarkBudget,
} from '../../process-benchmark';

const execFileAsync = promisify(execFile);
const repositoryRoot = resolve(import.meta.dirname, '../../../..');
const IDLE_SETTLE_MS = 10_000;
const IDLE_DURATION_MS = 30_000;
const ACTION_WARMUP_COUNT = 2;
const ACTION_SAMPLE_COUNT = 20;
const STARTUP_BUDGET: BenchmarkBudget = {
  p95Us: 30_000_000,
  p99Us: 30_000_000,
  maxUs: 30_000_000,
  minimumSamples: 1,
  minimumDurationMs: 0,
};
const ACTION_BUDGET: BenchmarkBudget = {
  p95Us: 500_000,
  p99Us: 1_000_000,
  maxUs: 2_000_000,
  minimumSamples: ACTION_SAMPLE_COUNT,
  minimumDurationMs: 0,
};
const WORKING_SET_BUDGET_BYTES = 1_073_741_824;
const PRIVATE_BYTES_BUDGET = 1_610_612_736;
const IDLE_CPU_CORE_PERCENT_BUDGET = 10;
const IDLE_RENDERER_FRAME_DELTA_BUDGET = 0;
const EXECUTABLE_BYTES_BUDGET = 104_857_600;

interface ProcessTreeSnapshot {
  readonly timestampUnixMs: number;
  readonly rootStartedUnixMs: number;
  readonly processCount: number;
  readonly workingSetBytes: number;
  readonly privateBytes: number;
  readonly cpuSeconds: number;
  readonly processes: ReadonlyArray<ProcessSnapshot>;
}

interface ProcessSnapshot {
  readonly processId: number;
  readonly parentProcessId: number;
  readonly startedUnixMs: number;
  readonly name: string;
  readonly workingSetBytes: number;
  readonly privateBytes: number;
  readonly cpuSeconds: number;
}

function numberField(value: unknown, name: string): number {
  const field = Number(Reflect.get(value ?? {}, name));
  if (!Number.isFinite(field)) throw new TypeError(`Process benchmark field ${name} is unavailable.`);
  return field;
}

function parseProcessTreeSnapshot(value: unknown): ProcessTreeSnapshot {
  const processes = Reflect.get(value ?? {}, 'processes');
  if (!Array.isArray(processes)) throw new TypeError('Process benchmark process rows are unavailable.');
  return {
    timestampUnixMs: numberField(value, 'timestampUnixMs'),
    rootStartedUnixMs: numberField(value, 'rootStartedUnixMs'),
    processCount: numberField(value, 'processCount'),
    workingSetBytes: numberField(value, 'workingSetBytes'),
    privateBytes: numberField(value, 'privateBytes'),
    cpuSeconds: numberField(value, 'cpuSeconds'),
    processes: processes.map((process) => ({
      processId: numberField(process, 'processId'),
      parentProcessId: numberField(process, 'parentProcessId'),
      startedUnixMs: numberField(process, 'startedUnixMs'),
      name: String(Reflect.get(process ?? {}, 'name') ?? ''),
      workingSetBytes: numberField(process, 'workingSetBytes'),
      privateBytes: numberField(process, 'privateBytes'),
      cpuSeconds: numberField(process, 'cpuSeconds'),
    })),
  };
}

async function readWindowsProcessTree(rootProcessId: number): Promise<ProcessTreeSnapshot> {
  if (!Number.isInteger(rootProcessId) || rootProcessId <= 0) {
    throw new TypeError('Tauri application process identifier is invalid.');
  }
  const script = String.raw`
$ErrorActionPreference = 'Stop'
$rootProcessId = ${rootProcessId}
$rows = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CreationDate)
$parentById = @{}
$startById = @{}
foreach ($row in $rows) {
  $parentById[[int]$row.ProcessId] = [int]$row.ParentProcessId
  $startById[[int]$row.ProcessId] = [DateTimeOffset]::new($row.CreationDate.ToUniversalTime()).ToUnixTimeMilliseconds()
}
$rootStartedUnixMs = [int64]$startById[$rootProcessId]
$ids = [System.Collections.Generic.HashSet[int]]::new()
[void]$ids.Add($rootProcessId)
do {
  $added = $false
  foreach ($row in $rows) {
    $processId = [int]$row.ProcessId
    $parentProcessId = [int]$row.ParentProcessId
    $startedUnixMs = [int64]$startById[$processId]
    $parentStartedUnixMs = [int64]$startById[$parentProcessId]
    if (
      $ids.Contains($parentProcessId) -and
      $startedUnixMs -ge $rootStartedUnixMs -and
      $startedUnixMs -ge $parentStartedUnixMs -and
      $ids.Add($processId)
    ) { $added = $true }
  }
} while ($added)
$processes = @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
$root = Get-Process -Id $rootProcessId -ErrorAction Stop
$workingSetBytes = [uint64]0
$privateBytes = [uint64]0
$cpuSeconds = 0.0
$processRows = @()
foreach ($process in $processes) {
  $workingSetBytes += [uint64]$process.WorkingSet64
  $privateBytes += [uint64]$process.PrivateMemorySize64
  $cpuSeconds += $process.TotalProcessorTime.TotalSeconds
  $processRows += [pscustomobject]@{
    processId = [int]$process.Id
    parentProcessId = [int]$parentById[[int]$process.Id]
    startedUnixMs = [int64]$startById[[int]$process.Id]
    name = [string]$process.ProcessName
    workingSetBytes = [uint64]$process.WorkingSet64
    privateBytes = [uint64]$process.PrivateMemorySize64
    cpuSeconds = $process.TotalProcessorTime.TotalSeconds
  }
}
[pscustomobject]@{
  timestampUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  rootStartedUnixMs = $rootStartedUnixMs
  processCount = $processes.Count
  workingSetBytes = $workingSetBytes
  privateBytes = $privateBytes
  cpuSeconds = $cpuSeconds
  processes = @($processRows)
} | ConvertTo-Json -Compress -Depth 4
`;
  const { stdout, stderr } = await execFileAsync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', script],
    { timeout: 15_000, windowsHide: true },
  );
  if (stderr.trim()) throw new Error(`Windows process-tree probe failed: ${stderr.trim()}`);
  return parseProcessTreeSnapshot(JSON.parse(stdout));
}

async function readRendererFrameIndex(): Promise<number> {
  const snapshot = await browser.tauri.execute(async ({ core }) =>
    core.invoke('viewport_e2e_surface_snapshot'),
  );
  return numberField(snapshot, 'frameIndex');
}

function processCpuBreakdown(
  before: ProcessTreeSnapshot,
  after: ProcessTreeSnapshot,
): ReadonlyArray<Record<string, number | string>> {
  const wallSeconds = (after.timestampUnixMs - before.timestampUnixMs) / 1_000;
  const beforeById = new Map(before.processes.map((process) => [process.processId, process]));
  return after.processes
    .flatMap((process) => {
      const previous = beforeById.get(process.processId);
      if (!previous || !(wallSeconds > 0)) return [];
      const cpuSecondsDelta = process.cpuSeconds - previous.cpuSeconds;
      if (cpuSecondsDelta < 0) return [];
      return [
        {
          processId: process.processId,
          parentProcessId: process.parentProcessId,
          name: process.name,
          cpuSecondsDelta,
          cpuCorePercent: (cpuSecondsDelta / wallSeconds) * 100,
          workingSetBytes: process.workingSetBytes,
          privateBytes: process.privateBytes,
        },
      ];
    })
    .toSorted((left, right) => right.cpuCorePercent - left.cpuCorePercent);
}

async function measureLayoutActions(): Promise<{
  readonly samplesUs: Array<number>;
  readonly durationMs: number;
}> {
  const app = $('[data-testid="atlas-app"]');
  let currentMode = await app.getAttribute('data-layout-mode');
  const toggle = async () => {
    const targetMode = currentMode === 'grid' ? 'canvas' : 'grid';
    const selector = targetMode === 'grid' ? '[data-testid="layout-grid"]' : '[data-testid="layout-canvas"]';
    await $(selector).click();
    await browser.waitUntil(async () => (await app.getAttribute('data-layout-mode')) === targetMode, {
      timeout: 2_000,
      interval: 5,
      timeoutMsg: `Layout mode did not become ${targetMode}.`,
    });
    currentMode = targetMode;
  };
  for (let index = 0; index < ACTION_WARMUP_COUNT; index += 1) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Warmup must preserve sequential visible state transitions.
    await toggle();
  }
  const measuredStarted = performance.now();
  const samplesUs: Array<number> = [];
  for (let index = 0; index < ACTION_SAMPLE_COUNT; index += 1) {
    const started = performance.now();
    // oxlint-disable-next-line eslint/no-await-in-loop -- Action-to-visible latency is inherently sequential.
    await toggle();
    samplesUs.push(Math.round((performance.now() - started) * 1_000));
  }
  return { samplesUs, durationMs: performance.now() - measuredStarted };
}

describe('Infinite Viewer Windows process benchmark', () => {
  it('measures cold process usability, action visibility, idle resources, and release artifact size', async () => {
    const app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed({ timeout: 30_000 });
    const usableUnixMs = Date.now();
    const rootProcessId = Number(
      await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')),
    );
    const startupSnapshot = await readWindowsProcessTree(rootProcessId);
    const startupUs = Math.max((usableUnixMs - startupSnapshot.rootStartedUnixMs) * 1_000, 0);
    await delay(IDLE_SETTLE_MS);
    const rendererFrameIndexBeforeIdle = await readRendererFrameIndex();
    const beforeIdle = await readWindowsProcessTree(rootProcessId);
    await delay(IDLE_DURATION_MS);
    const afterIdle = await readWindowsProcessTree(rootProcessId);
    const rendererFrameIndexAfterIdle = await readRendererFrameIndex();
    const idleRendererFrameDelta = rendererFrameIndexAfterIdle - rendererFrameIndexBeforeIdle;
    const idleCpuCorePercent = cpuCorePercent(beforeIdle, afterIdle);
    const idleProcessCpu = processCpuBreakdown(beforeIdle, afterIdle);
    const action = await measureLayoutActions();
    const startupSummary = summarizeMicroseconds([startupUs]);
    const actionSummary = summarizeMicroseconds(action.samplesUs);

    const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
    if (!configuredBinary) throw new TypeError('INFINITE_VIEWER_E2E_BINARY is unavailable.');
    const executableBytes = (await stat(resolve(repositoryRoot, configuredBinary))).size;
    const resourcePassed =
      afterIdle.workingSetBytes <= WORKING_SET_BUDGET_BYTES &&
      afterIdle.privateBytes <= PRIVATE_BYTES_BUDGET &&
      idleCpuCorePercent <= IDLE_CPU_CORE_PERCENT_BUDGET &&
      idleRendererFrameDelta >= 0 &&
      idleRendererFrameDelta <= IDLE_RENDERER_FRAME_DELTA_BUDGET &&
      executableBytes <= EXECUTABLE_BYTES_BUDGET;
    const startupPassed = benchmarkPasses(startupSummary, 0, STARTUP_BUDGET) && resourcePassed;
    const actionPassed = benchmarkPasses(actionSummary, action.durationMs, ACTION_BUDGET);
    const [shaResult, dirtyResult] = await Promise.all([
      execFileAsync('git', ['rev-parse', 'HEAD'], { cwd: repositoryRoot }),
      execFileAsync('git', ['status', '--porcelain'], { cwd: repositoryRoot }),
    ]);
    const gitSha = shaResult.stdout.trim();
    const machine =
      (process.env['INFINITE_VIEWER_BENCH_MACHINE'] ?? process.env['ATLAS_BENCH_MACHINE'])?.trim() ?? '';
    const evidenceValid = gitSha.length === 40 && dirtyResult.stdout.trim() === '' && machine.length > 0;
    const report = {
      schemaVersion: 1,
      profile: 'workstation',
      machine,
      gitSha,
      generatedAtUnixMs: Date.now(),
      releaseBuild: true,
      evidenceValid,
      passed: evidenceValid && startupPassed && actionPassed,
      scenarios: [
        {
          name: 'native-cold-start-to-usable',
          sampleCount: startupSummary.sampleCount,
          quantileSampleCount: startupSummary.sampleCount,
          warmupCount: 0,
          measuredDurationMs: startupUs / 1_000,
          p50Us: startupSummary.p50Us,
          p95Us: startupSummary.p95Us,
          p99Us: startupSummary.p99Us,
          maxUs: startupSummary.maxUs,
          budget: STARTUP_BUDGET,
          passed: startupPassed,
          details: {
            measurementBoundary: 'win32-process-start-to-webdriver-visible',
            processCold: true,
            profileCold: false,
            rootProcessId,
            idleSettleMs: IDLE_SETTLE_MS,
            idleDurationMs: afterIdle.timestampUnixMs - beforeIdle.timestampUnixMs,
            idleCpuCorePercent,
            idleCpuCorePercentBudget: IDLE_CPU_CORE_PERCENT_BUDGET,
            idleProcessCpu,
            rendererFrameIndexBeforeIdle,
            rendererFrameIndexAfterIdle,
            idleRendererFrameDelta,
            idleRendererFrameDeltaBudget: IDLE_RENDERER_FRAME_DELTA_BUDGET,
            workingSetBytes: afterIdle.workingSetBytes,
            workingSetBudgetBytes: WORKING_SET_BUDGET_BYTES,
            privateBytes: afterIdle.privateBytes,
            privateBytesBudget: PRIVATE_BYTES_BUDGET,
            processCount: afterIdle.processCount,
            artifactKind: 'unbundled-release-executable',
            artifactBytes: executableBytes,
            artifactBytesBudget: EXECUTABLE_BYTES_BUDGET,
            bundleActive: false,
            resourceSamples: [beforeIdle, afterIdle],
          },
        },
        {
          name: 'native-action-to-visible',
          sampleCount: actionSummary.sampleCount,
          quantileSampleCount: actionSummary.sampleCount,
          warmupCount: ACTION_WARMUP_COUNT,
          measuredDurationMs: action.durationMs,
          p50Us: actionSummary.p50Us,
          p95Us: actionSummary.p95Us,
          p99Us: actionSummary.p99Us,
          maxUs: actionSummary.maxUs,
          budget: ACTION_BUDGET,
          passed: actionPassed,
          details: {
            action: 'Grid/Canvas click to data-layout-mode',
            rawSamplesUs: action.samplesUs,
          },
        },
      ],
    };
    const outputPath =
      process.env['INFINITE_VIEWER_PROCESS_BENCH_OUTPUT'] ?? process.env['ATLAS_PROCESS_BENCH_OUTPUT'];
    if (!outputPath) throw new TypeError('INFINITE_VIEWER_PROCESS_BENCH_OUTPUT is unavailable.');
    await mkdir(dirname(outputPath), { recursive: true });
    await writeFile(outputPath, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
    expect(report.passed).toBe(true);
  });
});
