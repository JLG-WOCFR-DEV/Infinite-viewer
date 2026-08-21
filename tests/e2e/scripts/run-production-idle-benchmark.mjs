import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, readdir, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve, sep } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);
const repositoryRoot = resolve(import.meta.dirname, '../../..');
const IDLE_SETTLE_MS = 30_000;
const IDLE_DURATION_MS = 30_000;
const STARTUP_BUDGET_US = 30_000_000;
const IDLE_CPU_CORE_PERCENT_BUDGET = 10;
const WORKING_SET_BUDGET_BYTES = 1_073_741_824;
const PRIVATE_BYTES_BUDGET = 1_610_612_736;
const EXECUTABLE_BYTES_BUDGET = 104_857_600;
const PROFILE_PREFIX = 'infinite-viewer-production-idle-';

if (process.platform !== 'win32') throw new Error('Production idle benchmark currently requires Windows.');
const configuredBinary = process.env['INFINITE_VIEWER_PRODUCTION_BINARY'];
if (!configuredBinary) throw new Error('INFINITE_VIEWER_PRODUCTION_BINARY is required.');
const binaryPath = resolve(repositoryRoot, configuredBinary);
if (
  basename(binaryPath) !== 'infinite-viewer.exe' ||
  !binaryPath.replaceAll('\\', '/').includes('/target/release/')
) {
  throw new Error('Production idle benchmark requires target/release/infinite-viewer.exe.');
}
const machine = process.env['INFINITE_VIEWER_BENCH_MACHINE']?.trim() ?? '';
if (!machine) throw new Error('INFINITE_VIEWER_BENCH_MACHINE is required.');
const configuredOutput = process.env['INFINITE_VIEWER_PRODUCTION_IDLE_OUTPUT'];
if (!configuredOutput) throw new Error('INFINITE_VIEWER_PRODUCTION_IDLE_OUTPUT is required.');
const outputPath = resolve(repositoryRoot, configuredOutput);
const workerPath = join(dirname(binaryPath), 'infinite-viewer-media-worker.exe');
await Promise.all([stat(binaryPath), stat(workerPath)]);
const profileRoot = await mkdtemp(join(tmpdir(), PROFILE_PREFIX));
assertTemporaryProfile(profileRoot);
const roamingDirectory = join(profileRoot, 'roaming');
const localDirectory = join(profileRoot, 'local');
const appDataDirectory = join(profileRoot, 'app-data');
const appCacheDirectory = join(profileRoot, 'app-cache');
const webviewDirectory = join(profileRoot, 'webview2');
await Promise.all(
  [roamingDirectory, localDirectory, appDataDirectory, appCacheDirectory, webviewDirectory].map((directory) =>
    mkdir(directory),
  ),
);

let stderr = '';
let spawnError;
const child = spawn(binaryPath, [], {
  cwd: dirname(binaryPath),
  env: {
    ...process.env,
    APPDATA: roamingDirectory,
    LOCALAPPDATA: localDirectory,
    INFINITE_VIEWER_BENCH_PROFILE_ROOT: profileRoot,
    INFINITE_VIEWER_MEDIA_WORKER_PATH: workerPath,
    WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
  },
  stdio: ['ignore', 'ignore', 'pipe'],
  windowsHide: false,
});
child.stderr?.on('data', (chunk) => {
  if (stderr.length < 65_536) stderr += chunk.toString('utf8');
});
child.on('error', (error) => {
  spawnError = error;
});

try {
  const visibleUnixMs = await waitForMainWindow(child, 30_000);
  const startupSnapshot = await readProcessTree(child.pid);
  const startupUs = Math.max((visibleUnixMs - startupSnapshot.rootStartedUnixMs) * 1_000, 0);
  const listeningPorts = await readListeningPorts(child.pid);
  if (listeningPorts.includes(4445)) {
    throw new Error('Production binary unexpectedly exposes the embedded WebDriver port 4445.');
  }
  await delay(IDLE_SETTLE_MS);
  const { nativeProfileIsolated, webviewProfileIsolated } = await verifyProfileIsolation(profileRoot);
  const beforeIdle = await readProcessTree(child.pid);
  await delay(IDLE_DURATION_MS);
  const afterIdle = await readProcessTree(child.pid);
  const idleCpuCorePercent = cpuCorePercent(beforeIdle, afterIdle);
  const idleProcessCpu = processCpuBreakdown(beforeIdle, afterIdle);
  const executableBytes = (await stat(binaryPath)).size;
  const [shaResult, dirtyResult] = await Promise.all([
    execFileAsync('git', ['rev-parse', 'HEAD'], { cwd: repositoryRoot }),
    execFileAsync('git', ['status', '--porcelain'], { cwd: repositoryRoot }),
  ]);
  const gitSha = shaResult.stdout.trim();
  const evidenceValid =
    gitSha.length === 40 &&
    dirtyResult.stdout.trim() === '' &&
    nativeProfileIsolated &&
    webviewProfileIsolated;
  const passed =
    evidenceValid &&
    startupUs <= STARTUP_BUDGET_US &&
    idleCpuCorePercent <= IDLE_CPU_CORE_PERCENT_BUDGET &&
    afterIdle.workingSetBytes <= WORKING_SET_BUDGET_BYTES &&
    afterIdle.privateBytes <= PRIVATE_BYTES_BUDGET &&
    executableBytes <= EXECUTABLE_BYTES_BUDGET;
  const report = {
    schemaVersion: 1,
    profile: 'workstation',
    machine,
    gitSha,
    generatedAtUnixMs: Date.now(),
    releaseBuild: true,
    evidenceValid,
    passed,
    scenarios: [
      {
        name: 'native-production-idle',
        sampleCount: 1,
        quantileSampleCount: 1,
        warmupCount: 0,
        measuredDurationMs: startupUs / 1_000,
        p50Us: startupUs,
        p95Us: startupUs,
        p99Us: startupUs,
        maxUs: startupUs,
        budget: {
          p95Us: STARTUP_BUDGET_US,
          p99Us: STARTUP_BUDGET_US,
          maxUs: STARTUP_BUDGET_US,
          minimumSamples: 1,
          minimumDurationMs: 0,
        },
        passed,
        details: {
          measurementBoundary: 'win32-process-start-to-main-window-visible',
          processCold: true,
          profileCold: true,
          nativeProfileIsolated: true,
          webviewProfileIsolated: true,
          webdriverAttached: false,
          e2eFeatures: false,
          embeddedWebDriverListening: false,
          listeningPorts,
          rootProcessId: child.pid,
          idleSettleMs: IDLE_SETTLE_MS,
          idleDurationMs: afterIdle.timestampUnixMs - beforeIdle.timestampUnixMs,
          idleCpuCorePercent,
          idleCpuCorePercentBudget: IDLE_CPU_CORE_PERCENT_BUDGET,
          idleProcessCpu,
          workingSetBytes: afterIdle.workingSetBytes,
          workingSetBudgetBytes: WORKING_SET_BUDGET_BYTES,
          privateBytes: afterIdle.privateBytes,
          privateBytesBudget: PRIVATE_BYTES_BUDGET,
          processCount: afterIdle.processCount,
          artifactKind: 'unbundled-production-release-executable',
          artifactBytes: executableBytes,
          artifactBytesBudget: EXECUTABLE_BYTES_BUDGET,
          bundleActive: false,
          resourceSamples: [beforeIdle, afterIdle],
        },
      },
    ],
  };
  await mkdir(dirname(outputPath), { recursive: true });
  await writeFile(outputPath, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
  console.log(
    `Production idle benchmark: startup=${(startupUs / 1_000_000).toFixed(3)}s CPU=${idleCpuCorePercent.toFixed(3)}% one core processes=${afterIdle.processCount} passed=${String(passed)}`,
  );
  if (!passed) throw new Error('Production idle benchmark exceeded an unchanged budget.');
} catch (error) {
  if (child.exitCode !== null && stderr.trim()) {
    throw new Error(`Production application exited with code ${child.exitCode}: ${stderr.trim()}`, {
      cause: error,
    });
  }
  throw error;
} finally {
  await stopExactChildTree(child);
  assertTemporaryProfile(profileRoot);
  await rm(profileRoot, { recursive: true, force: true });
}

async function waitForMainWindow(application, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (spawnError) throw spawnError;
    if (application.exitCode !== null)
      throw new Error(`Production application exited with code ${application.exitCode}.`);
    try {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Window readiness probes must remain sequential and bounded.
      const { stdout } = await execFileAsync(
        'powershell.exe',
        [
          '-NoProfile',
          '-NonInteractive',
          '-Command',
          `(Get-Process -Id ${application.pid} -ErrorAction Stop).MainWindowHandle.ToInt64()`,
        ],
        { timeout: 5_000, windowsHide: true },
      );
      if (Number(stdout.trim()) > 0) return Date.now();
    } catch (error) {
      if (application.exitCode !== null) throw error;
    }
    // oxlint-disable-next-line eslint/no-await-in-loop -- The bounded poll interval prevents a busy Win32 probe loop.
    await delay(100);
  }
  throw new Error(`Production main window was not visible within ${timeoutMs} ms.`);
}

async function readListeningPorts(rootProcessId) {
  const { stdout } = await execFileAsync(
    'powershell.exe',
    [
      '-NoProfile',
      '-NonInteractive',
      '-Command',
      `@(Get-NetTCPConnection -OwningProcess ${rootProcessId} -State Listen -ErrorAction SilentlyContinue | Select-Object -ExpandProperty LocalPort) -join ','`,
    ],
    { timeout: 10_000, windowsHide: true },
  );
  return stdout.trim().split(',').filter(Boolean).map(Number).filter(Number.isFinite);
}

async function verifyProfileIsolation(root) {
  assertTemporaryProfile(root);
  const catalogPath = join(root, 'app-data', 'catalog', 'infinite-viewer.sqlite3');
  const webviewPath = join(root, 'webview2');
  const [catalog, webviewEntries] = await Promise.all([stat(catalogPath), readdir(webviewPath)]);
  const nativeProfileIsolated = catalog.isFile();
  const webviewProfileIsolated = webviewEntries.length > 0;
  if (!nativeProfileIsolated || !webviewProfileIsolated) {
    throw new Error('Production benchmark profile isolation was not established.');
  }
  return { nativeProfileIsolated, webviewProfileIsolated };
}

async function readProcessTree(rootProcessId) {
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
  const { stdout, stderr: probeError } = await execFileAsync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', script],
    { timeout: 15_000, windowsHide: true },
  );
  if (probeError.trim()) throw new Error(`Windows process-tree probe failed: ${probeError.trim()}`);
  return JSON.parse(stdout);
}

function cpuCorePercent(before, after) {
  const wallSeconds = (after.timestampUnixMs - before.timestampUnixMs) / 1_000;
  const cpuSeconds = after.cpuSeconds - before.cpuSeconds;
  if (!(wallSeconds > 0) || cpuSeconds < 0) throw new TypeError('CPU snapshots must be monotonic.');
  return (cpuSeconds / wallSeconds) * 100;
}

function processCpuBreakdown(before, after) {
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

async function stopExactChildTree(application) {
  if (application.exitCode !== null) return;
  await execFileAsync('taskkill.exe', ['/PID', String(application.pid), '/T', '/F'], {
    timeout: 10_000,
    windowsHide: true,
  }).catch(() => undefined);
  await Promise.race([once(application, 'exit'), delay(5_000)]);
}

function assertTemporaryProfile(path) {
  const resolvedPath = resolve(path);
  const temporaryRoot = resolve(tmpdir());
  if (
    !resolvedPath.startsWith(`${temporaryRoot}${sep}`) ||
    !basename(resolvedPath).startsWith(PROFILE_PREFIX)
  ) {
    throw new Error(`Refusing to use unsafe production benchmark profile path: ${resolvedPath}`);
  }
}
