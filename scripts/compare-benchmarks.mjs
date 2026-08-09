import { readFile } from 'node:fs/promises';

const [baselinePath, currentPath, ...options] = process.argv.slice(2);
if (!baselinePath || !currentPath) {
  throw new Error(
    'usage: node scripts/compare-benchmarks.mjs BASELINE.json CURRENT.json [--p95 0.15] [--p99 0.20]',
  );
}
const limits = parseOptions(options);
const baseline = JSON.parse(await readFile(baselinePath, 'utf8'));
const current = JSON.parse(await readFile(currentPath, 'utf8'));
assertEvidence(baseline, 'baseline');
assertEvidence(current, 'current');

if (baseline.profile !== current.profile) {
  throw new Error(`benchmark profiles differ: ${baseline.profile} vs ${current.profile}`);
}
if (baseline.machine !== current.machine) {
  throw new Error(`benchmark machines differ: ${baseline.machine} vs ${current.machine}`);
}

const baselineByName = new Map(baseline.scenarios.map((scenario) => [scenario.name, scenario]));
const comparisons = [];
for (const scenario of current.scenarios) {
  const previous = baselineByName.get(scenario.name);
  if (!previous) throw new Error(`baseline is missing scenario ${scenario.name}`);
  const p95Ratio = ratio(scenario.p95Us, previous.p95Us);
  const p99Ratio = ratio(scenario.p99Us, previous.p99Us);
  const passed = scenario.passed && p95Ratio <= 1 + limits.p95 && p99Ratio <= 1 + limits.p99;
  comparisons.push({
    name: scenario.name,
    baseline: { p95Us: previous.p95Us, p99Us: previous.p99Us },
    current: { p95Us: scenario.p95Us, p99Us: scenario.p99Us },
    regression: { p95: p95Ratio - 1, p99: p99Ratio - 1 },
    passed,
  });
}
const report = {
  schemaVersion: 1,
  baseline: { gitSha: baseline.gitSha, machine: baseline.machine, profile: baseline.profile },
  current: { gitSha: current.gitSha, machine: current.machine, profile: current.profile },
  limits,
  passed: comparisons.every(({ passed }) => passed),
  comparisons,
};
console.log(JSON.stringify(report, null, 2));
if (!report.passed) process.exitCode = 1;

function parseOptions(values) {
  const result = { p95: 0.15, p99: 0.2 };
  for (let index = 0; index < values.length; index += 2) {
    const key = values[index];
    const raw = values[index + 1];
    if (!raw) throw new Error(`${key} requires a decimal value`);
    const value = Number(raw);
    if (!Number.isFinite(value) || value < 0) throw new Error(`invalid regression limit: ${raw}`);
    if (key === '--p95') result.p95 = value;
    else if (key === '--p99') result.p99 = value;
    else throw new Error(`unknown option ${key}`);
  }
  return result;
}

function assertEvidence(reportValue, label) {
  if (reportValue.schemaVersion !== 1) throw new Error(`${label} benchmark schema is unsupported`);
  if (!reportValue.releaseBuild) throw new Error(`${label} benchmark was not produced by an optimized build`);
  if (!reportValue.evidenceValid) throw new Error(`${label} benchmark evidence is marked invalid`);
  if (!reportValue.gitSha || reportValue.gitSha === 'unknown')
    throw new Error(`${label} benchmark has no git SHA`);
  if (!reportValue.machine) throw new Error(`${label} benchmark has no machine identity`);
  if (!Array.isArray(reportValue.scenarios) || reportValue.scenarios.length === 0)
    throw new Error(`${label} benchmark has no scenarios`);
  for (const scenario of reportValue.scenarios) {
    if (!Number.isInteger(scenario.sampleCount) || scenario.sampleCount < 1) {
      throw new Error(`${label}/${scenario.name} has no samples`);
    }
    if (!Number.isFinite(scenario.measuredDurationMs) || scenario.measuredDurationMs < 0) {
      throw new Error(`${label}/${scenario.name} has invalid duration evidence`);
    }
  }
}

function ratio(currentValue, baselineValue) {
  if (baselineValue === 0) return currentValue === 0 ? 1 : Number.POSITIVE_INFINITY;
  return currentValue / baselineValue;
}
