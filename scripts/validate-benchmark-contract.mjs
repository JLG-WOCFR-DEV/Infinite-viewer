import { readFile } from 'node:fs/promises';

const budgets = JSON.parse(await readFile(new URL('../benchmarks/budgets.json', import.meta.url)));
const schema = JSON.parse(await readFile(new URL('../benchmarks/budgets.schema.json', import.meta.url)));
const source = await readFile(new URL('../crates/atlas-bench/src/main.rs', import.meta.url), 'utf8');
const corpusSource = await readFile(new URL('../crates/atlas-bench/src/corpus.rs', import.meta.url), 'utf8');
const reportSchema = JSON.parse(await readFile(new URL('../benchmarks/report.schema.json', import.meta.url)));
const comparison = await readFile(new URL('./compare-benchmarks.mjs', import.meta.url), 'utf8');
const processBenchmark = await readFile(
  new URL('../tests/e2e/specs/workstation/native-process.workstation.e2e.ts', import.meta.url),
  'utf8',
);
const panZoomBenchmark = await readFile(
  new URL('../tests/e2e/specs/workstation/native-pan-zoom.workstation.e2e.ts', import.meta.url),
  'utf8',
);
const gpuPowerObservation = await readFile(
  new URL('../tests/e2e/gpu-power-observation.ts', import.meta.url),
  'utf8',
);
const productionIdleBenchmark = await readFile(
  new URL('../tests/e2e/scripts/run-production-idle-benchmark.mjs', import.meta.url),
  'utf8',
);

assert(budgets.schemaVersion === 1, 'benchmark budget schema version must be 1');
assert(schema.properties.schemaVersion.const === 1, 'JSON schema and budget version diverge');
assert(reportSchema.properties.schemaVersion.const === 1, 'benchmark report schema version diverges');
assert(reportSchema.required.includes('evidenceValid'), 'benchmark report must expose evidence validity');
const scenarioSchema = reportSchema.properties.scenarios.items;
assert(
  scenarioSchema.required.includes('quantileSampleCount'),
  'benchmark report must expose complete quantile evidence',
);
assert(
  scenarioSchema.properties.budget.additionalProperties === false,
  'benchmark budget evidence must be strict',
);
for (const profile of ['smoke', 'ci', 'workstation']) {
  const scenarios = budgets.profiles[profile];
  assert(scenarios, `missing benchmark profile ${profile}`);
  for (const scenario of ['input-replay', 'spatial-query-50k', 'compare-layout-6', 'media-scheduler-100k']) {
    const budget = scenarios[scenario];
    assert(budget, `missing ${profile}/${scenario}`);
    assert(budget.p95Us <= budget.p99Us, `${profile}/${scenario}: p95 must not exceed p99`);
    assert(budget.p99Us <= budget.maxUs, `${profile}/${scenario}: p99 must not exceed max`);
    assert(
      Number.isInteger(budget.minimumSamples) && budget.minimumSamples >= 250,
      `${profile}/${scenario}: insufficient samples`,
    );
    assert(
      Number.isInteger(budget.minimumDurationMs) && budget.minimumDurationMs >= 0,
      `${profile}/${scenario}: invalid duration floor`,
    );
  }
  for (const [scenario, minimumSamples] of [
    ['corpus-scan-cold', 1],
    ['corpus-scan-warm', 3],
    ['corpus-catalog-apply-cold', 1],
    ['corpus-catalog-apply-warm', 3],
    ['corpus-browse-page', 1],
    ['corpus-preview-decode', 20],
    ['corpus-cache-write', 20],
    ['corpus-cache-read', 20],
  ]) {
    const budget = scenarios[scenario];
    assert(budget, `missing ${profile}/${scenario}`);
    assert(budget.p95Us <= budget.p99Us, `${profile}/${scenario}: p95 must not exceed p99`);
    assert(budget.p99Us <= budget.maxUs, `${profile}/${scenario}: p99 must not exceed max`);
    assert(budget.minimumSamples >= minimumSamples, `${profile}/${scenario}: insufficient samples`);
  }
}
const nativePanZoom = budgets.profiles.workstation['native-pan-zoom-60s'];
assert(nativePanZoom, 'missing workstation/native-pan-zoom-60s');
assert(nativePanZoom.p95Us <= nativePanZoom.p99Us, 'native pan/zoom p95 must not exceed p99');
assert(nativePanZoom.p99Us <= nativePanZoom.maxUs, 'native pan/zoom p99 must not exceed max');
assert(
  nativePanZoom.minimumSamples >= 180,
  'native pan/zoom must retain at least 180 input-to-frame samples',
);
assert(nativePanZoom.minimumDurationMs >= 60000, 'native pan/zoom must run for at least 60 seconds');
for (const [scenario, minimumSamples] of [
  ['native-cold-start-to-usable', 1],
  ['native-action-to-visible', 20],
]) {
  const budget = budgets.profiles.workstation[scenario];
  assert(budget, `missing workstation/${scenario}`);
  assert(budget.p95Us <= budget.p99Us, `${scenario}: p95 must not exceed p99`);
  assert(budget.p99Us <= budget.maxUs, `${scenario}: p99 must not exceed max`);
  assert(budget.minimumSamples >= minimumSamples, `${scenario}: insufficient samples`);
}
for (const token of [
  'p50_us',
  'p95_us',
  'p99_us',
  'max_us',
  'LatencyHistogram',
  '--gate',
  'release_build',
  'evidence_valid',
  'measured_duration_ms',
  'HISTOGRAM_MAX_US',
  'quantile_sample_count',
  'quantileOverflowCount',
  'run_media_scheduler',
]) {
  assert(source.includes(token), `benchmark runner is missing ${token}`);
}
for (const token of [
  'ExactSamples',
  'exact-nearest-rank',
  'residentBytesObserved',
  'corpus-preview-decode',
  'corpus-cache-write',
  'corpus-cache-read',
  'corpus-browse-page',
]) {
  assert(corpusSource.includes(token), `corpus benchmark runner is missing ${token}`);
}
for (const token of ['releaseBuild', 'evidenceValid', 'gitSha', 'machine', 'p95Ratio', 'p99Ratio']) {
  assert(comparison.includes(token), `benchmark comparison is missing ${token}`);
}
for (const token of [
  'win32-process-start-to-webdriver-visible',
  'rawSamplesUs',
  'resourceSamples',
  'idleCpuCorePercent',
  'idleRendererFrameDelta',
  'IDLE_RENDERER_FRAME_DELTA_BUDGET = 0',
  'idleProcessCpu',
  'processCpuBreakdown',
  'CreationDate',
  '$startedUnixMs -ge $rootStartedUnixMs',
  '$startedUnixMs -ge $parentStartedUnixMs',
  'workingSetBytes',
  'privateBytes',
  'artifactBytes',
  'bundleActive: false',
  'evidenceValid',
]) {
  assert(processBenchmark.includes(token), `native process benchmark is missing ${token}`);
}
for (const token of [
  'nvidia-smi/power.draw',
  "scope: 'system-wide GPU board'",
  "attribution: 'not attributable to the Infinite Viewer process tree'",
  'observationOnly: true',
  'energyGateClosed: false',
  'idleGpuPower',
  'activeGpuPower',
  'energyObservationWindows',
  'idleStartedUnixMs',
  'activeStartedUnixMs',
  'WARMUP_ITERATIONS',
  'resourceSamples',
]) {
  assert(panZoomBenchmark.includes(token), `native pan/zoom power observation is missing ${token}`);
}
for (const token of ['parseNvidiaPowerCsv', 'summarizeGpuPower', 'samplesWatts']) {
  assert(gpuPowerObservation.includes(token), `GPU power observation contract is missing ${token}`);
}
for (const token of [
  'native-production-idle',
  'const IDLE_SETTLE_MS = 30_000',
  'win32-process-start-to-main-window-visible',
  'webdriverAttached: false',
  'e2eFeatures: false',
  'profileCold: true',
  'embeddedWebDriverListening: false',
  'idleProcessCpu',
  'bundleActive: false',
  'assertTemporaryProfile',
  'stopExactChildTree',
  'CreationDate',
  '$startedUnixMs -ge $rootStartedUnixMs',
  '$startedUnixMs -ge $parentStartedUnixMs',
]) {
  assert(productionIdleBenchmark.includes(token), `production idle benchmark is missing ${token}`);
}
console.log(
  'Benchmark contract validated: release gate, exact corpus and bounded micro quantiles, process startup/action/idle evidence, observational GPU board power, RAM/cache evidence, baseline regression, 10k catalogue and media decode.',
);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}
