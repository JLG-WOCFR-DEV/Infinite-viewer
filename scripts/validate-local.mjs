import { mkdir, writeFile } from 'node:fs/promises';
import { availableParallelism, homedir } from 'node:os';
import { resolve } from 'node:path';
import { spawn } from 'node:child_process';

import { checkPythonEnvironment, resolvePythonExecutable } from './python-environment.mjs';

const checks = [
  ['scaffold', 'node', ['scripts/validate-scaffold.mjs']],
  ['viewer-truth', 'node', ['scripts/validate-viewer-truth.mjs']],
  ['workspace-manifests', 'python3', ['scripts/validate-workspace-manifests.py']],
  ['typescript-syntax', 'node', ['scripts/validate-typescript-syntax.mjs']],
  ['rust-structure', 'python3', ['scripts/validate-rust-structure.py']],
  ['rust-structure-regression', 'python3', ['scripts/test-rust-structure.py']],
  ['sqlite', 'python3', ['scripts/validate-sqlite.py']],
  ['media', 'python3', ['scripts/validate-media-fixtures.py']],
  ['media-validator-regression', 'python3', ['scripts/test-media-fixtures.py']],
  ['location-boundary', 'node', ['scripts/validate-location-boundary.mjs']],
  ['geometry', 'python3', ['scripts/validate-geometry.py']],
  ['selection', 'node', ['scripts/validate-selection.mjs']],
  ['preview-scheduling', 'node', ['scripts/validate-preview-scheduling.mjs']],
  ['visibility', 'python3', ['scripts/validate-visibility.py']],
  ['viewport-input', 'node', ['scripts/validate-viewport-input.mjs']],
  ['browse-window', 'node', ['scripts/validate-browse-window.mjs']],
  ['focus', 'node', ['scripts/validate-focus-mode.mjs']],
  ['batch-mutations', 'python3', ['scripts/validate-batch-mutations.py']],
  ['crop-session', 'node', ['scripts/validate-crop-session.mjs']],
  ['crop-interaction', 'python3', ['scripts/validate-crop-interaction.py']],
  ['accessibility', 'node', ['scripts/validate-accessibility.mjs']],
  ['worker-resilience', 'python3', ['scripts/validate-worker-resilience.py']],
  ['cache-maintenance', 'python3', ['scripts/validate-cache-maintenance.py']],
  ['capture-foundation', 'python3', ['scripts/validate-capture-foundation.py']],
  ['local-delivery', 'python3', ['scripts/validate-local-delivery.py']],
  ['delivery-queue', 'python3', ['scripts/validate-delivery-queue.py']],
  ['delivery-runtime', 'python3', ['scripts/validate-delivery-runtime.py']],
  ['delivery-plans', 'python3', ['scripts/validate-delivery-plans.py']],
  ['secret-store', 'python3', ['scripts/validate-secret-store.py']],
  ['pcloud-provider', 'python3', ['scripts/validate-pcloud-provider.py']],
  ['s3-provider', 'python3', ['scripts/validate-s3-provider.py']],
  ['filen-cli-provider', 'python3', ['scripts/validate-filen-cli-provider.py']],
  ['json-schemas', 'python3', ['scripts/validate-json-schemas.py']],
  ['artifact-safety', 'node', ['scripts/validate-artifact-safety.mjs']],
  ['benchmark-contract', 'node', ['scripts/validate-benchmark-contract.mjs']],
  ['benchmark-comparison', 'node', ['scripts/test-benchmark-comparison.mjs']],
  ['quality-gates', 'node', ['scripts/validate-quality-gates.mjs']],
  ['local-automation', 'node', ['scripts/validate-local-automation.mjs']],
  ['cargo-machete-contract', 'node', ['--test', 'scripts/test-cargo-machete.mjs']],
  ['python-environment', 'node', ['--test', 'scripts/test-python-environment.mjs']],
  ['setup-worktree', 'node', ['--test', 'scripts/test-setup-worktree.mjs']],
];

const parsedConcurrency = Number(optionValue('--concurrency') ?? process.env.ATLAS_VALIDATION_CONCURRENCY);
const concurrency =
  Number.isInteger(parsedConcurrency) && parsedConcurrency > 0
    ? parsedConcurrency
    : Math.min(4, availableParallelism());
const timeoutMs = Number(process.env.ATLAS_VALIDATION_TIMEOUT_MS ?? 180_000);
const workspaceRoot = process.cwd();
const python = resolvePythonExecutable({ workspaceRoot });
const pythonExecutable = python.executable;
if (checks.some(([, command]) => command === 'python3')) {
  // One readable line here instead of one stack trace per Python check.
  const pythonCheck = checkPythonEnvironment(python);
  if (!pythonCheck.ok) {
    console.error(pythonCheck.message);
    process.exit(1);
  }
}
const startedAt = new Date().toISOString();
const queue = [...checks];
const results = [];

await Promise.all(Array.from({ length: Math.min(concurrency, queue.length) }, worker));
results.sort((left, right) => left.index - right.index);

for (const result of results) {
  const marker = result.status === 'pass' ? 'PASS' : 'FAIL';
  console.log(`${marker.padEnd(4)} ${result.name.padEnd(25)} ${result.durationMs.toFixed(0)} ms`);
  if (result.status === 'fail') {
    const output = `${result.stdout}\n${result.stderr}`.trim();
    if (output) console.error(output.slice(-8_000));
  }
}

const failures = results.filter(({ status }) => status === 'fail');
const report = {
  schemaVersion: 1,
  startedAt,
  completedAt: new Date().toISOString(),
  concurrency,
  passed: failures.length === 0,
  summary: { pass: results.length - failures.length, fail: failures.length },
  checks: results,
};
await mkdir(resolve('artifacts/validation'), { recursive: true });
await writeFile(resolve('artifacts/validation/local.json'), `${JSON.stringify(report, null, 2)}\n`);
console.log(`Validation evidence: ${resolve('artifacts/validation/local.json')}`);
if (failures.length > 0) process.exitCode = 1;

async function worker() {
  while (queue.length > 0) {
    const check = queue.shift();
    if (!check) return;
    const index = checks.indexOf(check);
    const [name, command, args] = check;
    // oxlint-disable-next-line eslint/no-await-in-loop -- Each worker consumes one bounded check at a time.
    results.push(await runCheck(index, name, command, args));
  }
}

function runCheck(index, name, command, args) {
  return new Promise((resolveResult) => {
    const started = performance.now();
    const child = spawn(command === 'python3' ? pythonExecutable : command, args, {
      cwd: process.cwd(),
      env: { ...process.env, PYTHONUNBUFFERED: '1' },
      stdio: ['ignore', 'pipe', 'pipe'],
      shell: process.platform === 'win32',
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (chunk) => {
      stdout = appendBounded(stdout, chunk.toString());
    });
    child.stderr.on('data', (chunk) => {
      stderr = appendBounded(stderr, chunk.toString());
    });
    const timer = setTimeout(() => {
      child.kill('SIGTERM');
      setTimeout(() => child.kill('SIGKILL'), 1_000).unref();
    }, timeoutMs);
    child.once('error', (error) => {
      clearTimeout(timer);
      resolveResult({
        index,
        name,
        status: 'fail',
        exitCode: null,
        signal: null,
        durationMs: performance.now() - started,
        stdout: sanitizeOutput(stdout),
        stderr: sanitizeOutput(appendBounded(stderr, error.stack ?? error.message)),
      });
    });
    child.once('exit', (code, signal) => {
      clearTimeout(timer);
      resolveResult({
        index,
        name,
        status: code === 0 ? 'pass' : 'fail',
        exitCode: code,
        signal,
        durationMs: performance.now() - started,
        stdout: sanitizeOutput(stdout),
        stderr: sanitizeOutput(stderr),
      });
    });
  });
}

function appendBounded(current, addition) {
  const combined = current + addition;
  return combined.length <= 32_000 ? combined : combined.slice(-32_000);
}

function sanitizeOutput(output) {
  return output.replaceAll(workspaceRoot, '<workspace>').replaceAll(homedir(), '<home>');
}

function optionValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}
