import { appendFile, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const reportPath = process.argv[2];
if (!reportPath) throw new Error('Usage: node scripts/write-benchmark-summary.mjs REPORT.json');

let report;
try {
  report = JSON.parse(await readFile(resolve(reportPath), 'utf8'));
} catch (error) {
  throw new Error(
    `Benchmark summary requires a fresh readable report: ${error instanceof Error ? error.message : String(error)}`,
    { cause: error },
  );
}

const lines = [
  `## Infinite Viewer benchmark — ${report.profile}`,
  '',
  `Machine: \`${report.machine}\` · commit: \`${report.gitSha}\` · release: ${report.releaseBuild ? 'yes' : 'no'}`,
  '',
  '| Scenario | Samples | p50 | p95 / budget | p99 / budget | max / budget | Result |',
  '|---|---:|---:|---:|---:|---:|:---:|',
];
for (const scenario of report.scenarios ?? []) {
  lines.push(
    `| ${scenario.name} | ${scenario.sampleCount.toLocaleString('en-US')} | ${formatUs(scenario.p50Us)} | ${formatUs(scenario.p95Us)} / ${formatUs(scenario.budget.p95Us)} | ${formatUs(scenario.p99Us)} / ${formatUs(scenario.budget.p99Us)} | ${formatUs(scenario.maxUs)} / ${formatUs(scenario.budget.maxUs)} | ${scenario.passed ? 'PASS' : 'FAIL'} |`,
  );
}
lines.push('', `Overall: **${report.passed ? 'PASS' : 'FAIL'}**`, '');
const markdown = `${lines.join('\n')}\n`;
console.log(markdown);
if (process.env.GITHUB_STEP_SUMMARY) {
  await appendFile(process.env.GITHUB_STEP_SUMMARY, markdown);
}

function formatUs(value) {
  if (!Number.isFinite(value)) return 'n/a';
  return value >= 1000 ? `${(value / 1000).toFixed(2)} ms` : `${value.toFixed(1)} µs`;
}
