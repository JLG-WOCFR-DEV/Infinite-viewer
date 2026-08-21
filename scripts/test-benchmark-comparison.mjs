import { mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const directory = await mkdtemp(join(tmpdir(), 'infinite-viewer-benchmark-comparison-'));
const baseline = report('baseline', 'controlled-m4', 100, 150);
const acceptable = report('current-pass', 'controlled-m4', 110, 170);
const regression = report('current-fail', 'controlled-m4', 140, 210);
const otherMachine = report('other-machine', 'different-host', 100, 150);

await Promise.all(
  Object.entries({ baseline, acceptable, regression, otherMachine }).map(([name, payload]) =>
    writeFile(join(directory, `${name}.json`), `${JSON.stringify(payload)}\n`),
  ),
);

assertRun('acceptable comparison', 'acceptable.json', 0);
assertRun('p95 regression', 'regression.json', 1);
assertRun('machine mismatch', 'otherMachine.json', 1);
console.log(
  'Benchmark comparison validated: same-machine evidence passes, p95 regression and machine mismatch fail.',
);

function assertRun(label, current, expected) {
  const result = spawnSync(
    process.execPath,
    [
      'scripts/compare-benchmarks.mjs',
      join(directory, 'baseline.json'),
      join(directory, current),
      '--p95',
      '0.15',
      '--p99',
      '0.20',
    ],
    { encoding: 'utf8' },
  );
  if (result.status !== expected) {
    throw new Error(
      `${label}: expected exit ${expected}, got ${result.status}\n${result.stdout}\n${result.stderr}`,
    );
  }
}

function report(gitSha, machine, p95Us, p99Us) {
  return {
    schemaVersion: 1,
    profile: 'workstation',
    machine,
    gitSha,
    generatedAtUnixMs: 1,
    releaseBuild: true,
    evidenceValid: true,
    targetRefreshHz: 120,
    frameBudgetMs: 8.333,
    passed: true,
    scenarios: [
      {
        name: 'input-replay',
        sampleCount: 25_000,
        quantileSampleCount: 25_000,
        warmupCount: 1_000,
        measuredDurationMs: 60_000,
        p50Us: p95Us / 2,
        p95Us,
        p99Us,
        maxUs: p99Us * 2,
        budget: {
          p95Us: 250,
          p99Us: 500,
          maxUs: 5_000,
          minimumSamples: 1_000,
          minimumDurationMs: 0,
        },
        passed: true,
        details: {},
      },
    ],
  };
}
