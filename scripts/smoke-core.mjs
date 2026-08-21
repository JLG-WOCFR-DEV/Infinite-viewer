import { mkdir, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { homedir } from 'node:os';
import { resolve } from 'node:path';

const strict = process.argv.includes('--strict');
const quick = process.argv.includes('--quick');
const artifactPath = resolve('artifacts/smoke/core.json');
const workspaceRoot = process.cwd();
const startedAt = new Date().toISOString();

const steps = [];
const commandAvailable = (command, args = ['--version']) =>
  spawnSync(command, args, { encoding: 'utf8', shell: process.platform === 'win32' }).status === 0;

function run(name, command, args, options = {}) {
  if (options.when === false) {
    steps.push({ name, status: 'skip', reason: options.reason ?? 'prerequisite unavailable' });
    return;
  }
  const started = performance.now();
  const result = spawnSync(command, args, {
    cwd: options.cwd,
    encoding: 'utf8',
    env: { ...process.env, ...options.env },
    shell: process.platform === 'win32',
    timeout: options.timeoutMs ?? 180_000,
    maxBuffer: 8 * 1024 * 1024,
  });
  steps.push({
    name,
    status: result.status === 0 ? 'pass' : 'fail',
    exitCode: result.status,
    signal: result.signal,
    durationMs: Math.round((performance.now() - started) * 100) / 100,
    stdoutTail: sanitizeOutput((result.stdout ?? '').slice(-4_000)),
    stderrTail: sanitizeOutput((result.stderr ?? '').slice(-4_000)),
  });
}

const hasCargo = commandAvailable('cargo');
const hasNextest = hasCargo && commandAvailable('cargo', ['nextest', '--version']);
const hasNodeModules = existsSync(
  resolve('node_modules', '.bin', process.platform === 'win32' ? 'oxlint.cmd' : 'oxlint'),
);

run('repository-contracts', 'npm', ['run', 'validate:local'], { timeoutMs: 300_000 });
run('frontend-format', 'npm', ['run', 'format:check'], {
  when: hasNodeModules,
  reason: 'npm dependencies are not installed',
});
run('frontend-lint', 'npm', ['run', 'lint'], {
  when: hasNodeModules,
  reason: 'npm dependencies are not installed',
});
run('frontend-unit-tests', 'npm', ['run', 'test'], {
  when: hasNodeModules,
  reason: 'npm dependencies are not installed',
  timeoutMs: 300_000,
});
run('rust-format', 'cargo', ['fmt', '--all', '--', '--check'], {
  when: hasCargo,
  reason: 'Cargo is not installed',
});
run(
  'rust-core-check',
  'cargo',
  ['check', '--locked', '--workspace', '--exclude', 'infinite-viewer-desktop', '--all-targets'],
  {
    when: hasCargo,
    reason: 'Cargo is not installed',
    timeoutMs: 600_000,
  },
);
run(
  'rust-core-tests',
  'cargo',
  hasNextest
    ? ['nextest', 'run', '--locked', '--workspace', '--exclude', 'infinite-viewer-desktop', '--profile', 'ci']
    : ['test', '--locked', '--workspace', '--exclude', 'infinite-viewer-desktop'],
  { when: hasCargo, reason: 'Cargo is not installed', timeoutMs: 600_000 },
);
if (!quick) {
  run('delivery-smoke', 'cargo', ['run', '--locked', '-p', 'atlas-delivery-lab', '--', 'smoke-local'], {
    when: hasCargo,
    reason: 'Cargo is not installed',
    timeoutMs: 300_000,
  });
  run('hdr-contract-smoke', 'cargo', ['run', '--locked', '-p', 'atlas-hdr-lab', '--', 'inspect-synthetic'], {
    when: hasCargo,
    reason: 'Cargo is not installed',
    timeoutMs: 300_000,
  });
  run(
    'benchmark-smoke',
    'cargo',
    [
      'run',
      '--locked',
      '-p',
      'infinite-viewer-bench',
      '--release',
      '--',
      '--profile',
      'smoke',
      '--gate',
      '--output',
      'artifacts/benchmarks/smoke.json',
    ],
    { when: hasCargo, reason: 'Cargo is not installed', timeoutMs: 600_000 },
  );
}

const failures = steps.filter(({ status }) => status === 'fail');
const skips = steps.filter(({ status }) => status === 'skip');
const report = {
  schemaVersion: 1,
  startedAt,
  completedAt: new Date().toISOString(),
  strict,
  quick,
  passed: failures.length === 0 && (!strict || skips.length === 0),
  summary: {
    pass: steps.filter(({ status }) => status === 'pass').length,
    fail: failures.length,
    skip: skips.length,
  },
  steps,
};
await mkdir(resolve('artifacts/smoke'), { recursive: true });
await writeFile(artifactPath, `${JSON.stringify(report, null, 2)}\n`);
for (const step of steps) {
  console.log(`${step.status.toUpperCase().padEnd(4)} ${step.name}`);
}
console.log(`Smoke evidence: ${artifactPath}`);
if (!report.passed) process.exitCode = 1;

function sanitizeOutput(output) {
  return output.replaceAll(workspaceRoot, '<workspace>').replaceAll(homedir(), '<home>');
}
