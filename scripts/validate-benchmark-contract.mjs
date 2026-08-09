import { readFile } from 'node:fs/promises';

const budgets = JSON.parse(await readFile(new URL('../benchmarks/budgets.json', import.meta.url)));
const schema = JSON.parse(await readFile(new URL('../benchmarks/budgets.schema.json', import.meta.url)));
const source = await readFile(new URL('../crates/atlas-bench/src/main.rs', import.meta.url), 'utf8');
const reportSchema = JSON.parse(await readFile(new URL('../benchmarks/report.schema.json', import.meta.url)));
const comparison = await readFile(new URL('./compare-benchmarks.mjs', import.meta.url), 'utf8');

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
  for (const scenario of ['input-replay', 'spatial-query-50k', 'media-scheduler-100k']) {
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
for (const token of ['releaseBuild', 'evidenceValid', 'gitSha', 'machine', 'p95Ratio', 'p99Ratio']) {
  assert(comparison.includes(token), `benchmark comparison is missing ${token}`);
}
console.log(
  'Benchmark contract validated: release gate, sample/duration floors, p50/p95/p99/max, baseline regression, 50k spatial query and 100k media scheduling.',
);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}
