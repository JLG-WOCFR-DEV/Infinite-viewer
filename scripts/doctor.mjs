#!/usr/bin/env node

import { existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';

const full = process.argv.includes('--full');
const strict = full || process.argv.includes('--strict');
const jsonOutput = process.argv.includes('--json');
const root = new URL('../', import.meta.url);
const pythonExecutable =
  process.env.INFINITE_VIEWER_PYTHON ??
  process.env.ATLAS_PYTHON ??
  (process.platform === 'win32' ? 'python' : 'python3');

const checks = [];

function run(command, args = [], options = {}) {
  const result = spawnSync(command, args, {
    cwd: root,
    encoding: 'utf8',
    shell: process.platform === 'win32',
    ...options,
  });

  return {
    command: [command, ...args].join(' '),
    available: result.error?.code !== 'ENOENT',
    status: result.status,
    stdout: result.stdout?.trim() ?? '',
    stderr: result.stderr?.trim() ?? '',
  };
}

function versionCheck(name, command, args = ['--version'], required = true) {
  const result = run(command, args);
  const ok = result.available && result.status === 0;
  checks.push({
    name,
    category: 'toolchain',
    required,
    ok,
    detail: ok ? result.stdout || result.stderr : 'unavailable',
  });
  return ok;
}

function commandCheck(name, command, args, required = true) {
  const result = run(command, args, { stdio: jsonOutput ? 'pipe' : 'inherit' });
  const ok = result.available && result.status === 0;
  checks.push({
    name,
    category: 'validation',
    required,
    ok,
    detail: ok ? 'passed' : result.available ? `exit ${result.status}` : 'unavailable',
  });
  return ok;
}

const nodeOk = versionCheck('Node.js', 'node');
const npmOk = versionCheck('npm', 'npm');
versionCheck('Git', 'git');
const pythonOk = versionCheck('Python', pythonExecutable);
const cargoOk = versionCheck('Cargo', 'cargo', ['--version'], strict);
const rustcOk = versionCheck('rustc', 'rustc', ['--version'], strict);
const rustfmtOk = versionCheck('rustfmt', 'rustfmt', ['--version'], strict);
const clippyOk = versionCheck('Clippy', 'cargo', ['clippy', '--version'], strict);
const nextestOk = versionCheck('cargo-nextest', 'cargo', ['nextest', '--version'], strict);
const taploOk = versionCheck('Taplo', 'taplo', ['--version'], strict);
versionCheck('cargo-deny', 'cargo', ['deny', '--version'], false);
versionCheck('cargo-audit', 'cargo', ['audit', '--version'], false);

if (nodeOk && npmOk && pythonOk) {
  commandCheck('Offline scaffold, TypeScript syntax and SQLite checks', 'npm', ['run', 'validate:local']);
}

for (const [name, relativePath] of [
  ['npm lockfile', '../package-lock.json'],
  ['Cargo lockfile', '../Cargo.lock'],
]) {
  const present = existsSync(new URL(relativePath, import.meta.url));
  checks.push({
    name,
    category: 'reproducibility',
    required: strict,
    ok: present,
    detail: present ? 'present' : 'generate and commit on a connected toolchain',
  });
}

const dependenciesInstalled = existsSync(new URL('../node_modules', import.meta.url));
checks.push({
  name: 'Frontend dependencies installed',
  category: 'workspace',
  required: strict,
  ok: dependenciesInstalled,
  detail: dependenciesInstalled ? 'node_modules present' : 'run npm install',
});

if (dependenciesInstalled && npmOk) {
  if (taploOk) commandCheck('TOML format and validation', 'npm', ['run', 'toml:check'], strict);
  commandCheck('Frontend format', 'npm', ['run', 'format:check'], strict);
  commandCheck('Frontend lint', 'npm', ['run', 'lint'], strict);
  commandCheck('Frontend typecheck', 'npm', ['run', 'typecheck'], strict);
  commandCheck('Frontend tests', 'npm', ['run', 'test'], strict);
}

if (cargoOk && rustcOk && rustfmtOk && clippyOk) {
  commandCheck('Rust format', 'cargo', ['fmt', '--all', '--', '--check'], strict);
  commandCheck('Rust check', 'cargo', ['check', '--locked', '--workspace'], strict);
  if (nextestOk) {
    commandCheck(
      'Rust Nextest',
      'cargo',
      ['nextest', 'run', '--locked', '--workspace', '--profile', 'ci'],
      strict,
    );
  } else {
    commandCheck('Rust tests fallback', 'cargo', ['test', '--locked', '--workspace'], strict);
  }
  commandCheck(
    'Rust Clippy',
    'cargo',
    ['clippy', '--locked', '--workspace', '--all-targets', '--', '-D', 'warnings'],
    strict,
  );
}

if (full && dependenciesInstalled && npmOk) {
  commandCheck('Browser E2E', 'npm', ['run', 'test:e2e:browser'], true);
}
if (full && cargoOk && rustcOk) {
  commandCheck(
    'Tauri E2E feature check',
    'cargo',
    ['check', '--locked', '-p', 'infinite-viewer-desktop', '--features', 'e2e'],
    true,
  );
  commandCheck('Benchmark smoke p95 gate', 'npm', ['run', 'bench:smoke'], true);
}

const failures = checks.filter((check) => check.required && !check.ok);
const result = {
  mode: full ? 'full' : strict ? 'strict' : 'local',
  ok: failures.length === 0,
  checks,
};

if (jsonOutput) {
  process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
} else {
  process.stdout.write('\nInfinite Viewer doctor\n');
  process.stdout.write('======================\n');
  for (const check of checks) {
    const marker = check.ok ? 'PASS' : check.required ? 'FAIL' : 'SKIP';
    process.stdout.write(`${marker.padEnd(4)}  ${check.name}: ${check.detail}\n`);
  }
  process.stdout.write(`\nResult: ${result.ok ? 'ready for this mode' : 'action required'}\n`);
}

process.exitCode = result.ok ? 0 : 1;
