// One rule for every local gate that runs Python: which interpreter, and whether it can run the suite.
//
// Order: INFINITE_VIEWER_PYTHON, then ATLAS_PYTHON, then the checkout's .venv, then the main repository's .venv
// (a linked worktree shares it), then python3 (python on Windows) from PATH. Nothing is installed or downloaded.
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { basename, dirname, isAbsolute, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const MINIMUM_PYTHON = Object.freeze([3, 11]);
export const REQUIRED_PYTHON_MODULES = Object.freeze(['jsonschema', 'PIL']);

// The probe must parse on any Python 3, so that an old interpreter still reports its version.
const PROBE = [
  'import json, sys',
  'missing = []',
  `for name in (${REQUIRED_PYTHON_MODULES.map((name) => `"${name}"`).join(', ')}):`,
  '    try:',
  '        __import__(name)',
  '    except Exception:',
  '        missing.append(name)',
  'print(json.dumps({"version": list(sys.version_info[:3]), "missing": missing}))',
].join('\n');

const requirement = `Python ${MINIMUM_PYTHON.join('.')} or newer with jsonschema and Pillow from requirements-dev.txt`;

export function venvPython(root, platform = process.platform) {
  return platform === 'win32' ? resolve(root, '.venv/Scripts/python.exe') : resolve(root, '.venv/bin/python');
}

/** The main checkout that owns the shared .git directory, or undefined outside git or in a bare repository. */
export function mainRepositoryRoot(workspaceRoot, run = spawnSync) {
  const result = run('git', ['rev-parse', '--git-common-dir'], {
    cwd: workspaceRoot,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'ignore'],
  });
  if (result.status !== 0 || typeof result.stdout !== 'string') return undefined;
  const reported = result.stdout.trim();
  if (!reported) return undefined;
  const commonDirectory = isAbsolute(reported) ? reported : resolve(workspaceRoot, reported);
  return basename(commonDirectory) === '.git' ? dirname(commonDirectory) : undefined;
}

/** Chooses the interpreter. Returns its command and a short label that names where it came from. */
export function resolvePythonExecutable({
  environment = process.env,
  workspaceRoot = process.cwd(),
  platform = process.platform,
  exists = existsSync,
  mainRoot = mainRepositoryRoot(workspaceRoot),
} = {}) {
  for (const name of ['INFINITE_VIEWER_PYTHON', 'ATLAS_PYTHON']) {
    if (environment[name]) return { executable: environment[name], source: name };
  }
  const workspaceCandidate = venvPython(workspaceRoot, platform);
  if (exists(workspaceCandidate)) return { executable: workspaceCandidate, source: 'checkout .venv' };
  if (mainRoot && resolve(mainRoot) !== resolve(workspaceRoot)) {
    const mainCandidate = venvPython(mainRoot, platform);
    if (exists(mainCandidate)) return { executable: mainCandidate, source: 'main repository .venv' };
  }
  return platform === 'win32'
    ? { executable: 'python', source: 'python from PATH' }
    : { executable: 'python3', source: 'python3 from PATH' };
}

/**
 * Runs the probe once. Returns { ok: true, version } or { ok: false, message } where message is a single line.
 */
export function checkPythonEnvironment({ executable, source }, run = spawnSync) {
  const result = run(executable, ['-c', PROBE], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    timeout: 30_000,
  });
  const failure = (detail) => ({ ok: false, message: oneLine(`Python check failed: ${source} ${detail}.`) });
  if (result.error) {
    return result.error.code === 'ENOENT'
      ? failure(`was not found; the local suite needs ${requirement}`)
      : failure(
          `could not run (${result.error.code ?? result.error.message}); the local suite needs ${requirement}`,
        );
  }
  if (result.status !== 0) {
    return failure(
      `exited with status ${result.status ?? result.signal}; the local suite needs ${requirement}`,
    );
  }
  let report;
  try {
    report = JSON.parse(result.stdout.trim().split('\n').at(-1));
  } catch {
    return failure(`did not answer the version probe; the local suite needs ${requirement}`);
  }
  const version = Array.isArray(report?.version) ? report.version.map(Number) : [];
  const missing = Array.isArray(report?.missing) ? report.missing.map(String) : [];
  const shown = version.length > 0 ? version.join('.') : 'unknown';
  if (!versionAtLeast(version, MINIMUM_PYTHON)) {
    return failure(`is Python ${shown}; the local suite needs ${requirement}`);
  }
  if (missing.length > 0) {
    return failure(
      `(Python ${shown}) cannot import ${missing.join(' and ')}; install requirements-dev.txt into it`,
    );
  }
  return { ok: true, version: shown };
}

export function versionAtLeast(version, minimum) {
  for (const [index, required] of minimum.entries()) {
    const actual = version[index];
    if (!Number.isInteger(actual)) return false;
    if (actual !== required) return actual > required;
  }
  return true;
}

function oneLine(text) {
  return text.replaceAll(/\s+/gu, ' ').trim();
}

// `node scripts/python-environment.mjs [<executable> <label>]` prints one line and exits 0 or 1.
const invokedPath = process.argv[1] ? resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) {
  const [executable, source] = process.argv.slice(2);
  const interpreter = executable ? { executable, source: source || executable } : resolvePythonExecutable();
  const check = checkPythonEnvironment(interpreter);
  if (check.ok) console.log(`Python ${check.version} (${interpreter.source}) can run the local suite.`);
  else {
    console.error(check.message);
    process.exitCode = 1;
  }
}
