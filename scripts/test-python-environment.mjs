import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmod, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  checkPythonEnvironment,
  mainRepositoryRoot,
  resolvePythonExecutable,
  venvPython,
  versionAtLeast,
} from './python-environment.mjs';

const repositoryRoot = resolve(fileURLToPath(new URL('../', import.meta.url)));
const worktree = resolve('/work/tree');
const main = resolve('/work/main');
const existing = (...paths) => {
  const known = new Set(paths);
  return (path) => known.has(path);
};
const choose = (options) =>
  resolvePythonExecutable({
    environment: {},
    workspaceRoot: worktree,
    platform: 'darwin',
    mainRoot: main,
    ...options,
  });

await test('an explicit interpreter wins over every .venv', () => {
  const everything = existing(venvPython(worktree, 'darwin'), venvPython(main, 'darwin'));
  assert.deepEqual(choose({ environment: { INFINITE_VIEWER_PYTHON: '/opt/py' }, exists: everything }), {
    executable: '/opt/py',
    source: 'INFINITE_VIEWER_PYTHON',
  });
  assert.deepEqual(choose({ environment: { ATLAS_PYTHON: '/opt/legacy' }, exists: everything }), {
    executable: '/opt/legacy',
    source: 'ATLAS_PYTHON',
  });
});

await test("the checkout's .venv comes before the main repository's", () => {
  const chosen = choose({ exists: existing(venvPython(worktree, 'darwin'), venvPython(main, 'darwin')) });
  assert.deepEqual(chosen, { executable: join(worktree, '.venv/bin/python'), source: 'checkout .venv' });
});

await test("a worktree without .venv uses the main repository's", () => {
  const chosen = choose({ exists: existing(venvPython(main, 'darwin')) });
  assert.deepEqual(chosen, { executable: join(main, '.venv/bin/python'), source: 'main repository .venv' });
});

await test('without any .venv the interpreter comes from PATH', () => {
  assert.deepEqual(choose({ exists: existing() }), { executable: 'python3', source: 'python3 from PATH' });
  assert.deepEqual(choose({ exists: existing(), platform: 'win32', mainRoot: null }), {
    executable: 'python',
    source: 'python from PATH',
  });
});

await test('Windows looks for Scripts/python.exe', () => {
  const chosen = choose({ platform: 'win32', exists: existing(venvPython(main, 'win32')) });
  assert.equal(chosen.executable, join(main, '.venv/Scripts/python.exe'));
});

const answer =
  (stdout, status = 0) =>
  () => ({ status, stdout });

await test('the main repository is found from git, relative or absolute', () => {
  assert.equal(mainRepositoryRoot(main, answer('.git\n')), main);
  assert.equal(mainRepositoryRoot(worktree, answer(`${join(main, '.git')}\n`)), main);
  assert.equal(mainRepositoryRoot(worktree, answer('/srv/bare.git\n')), undefined);
  assert.equal(mainRepositoryRoot(worktree, answer('', 128)), undefined);
  assert.equal(mainRepositoryRoot(repositoryRoot) !== undefined, true);
});

await test('version comparison', () => {
  assert.equal(versionAtLeast([3, 11, 0], [3, 11]), true);
  assert.equal(versionAtLeast([3, 12], [3, 11]), true);
  assert.equal(versionAtLeast([4, 0], [3, 11]), true);
  assert.equal(versionAtLeast([3, 9, 6], [3, 11]), false);
  assert.equal(versionAtLeast([2, 7], [3, 11]), false);
  assert.equal(versionAtLeast([], [3, 11]), false);
});

const probe = (report) => () => ({ status: 0, stdout: `${JSON.stringify(report)}\n`, stderr: '' });
const interpreter = { executable: 'python3', source: 'python3 from PATH' };

await test('a good interpreter passes', () => {
  assert.deepEqual(checkPythonEnvironment(interpreter, probe({ version: [3, 12, 13], missing: [] })), {
    ok: true,
    version: '3.12.13',
  });
});

const refusals = [
  {
    name: 'an old interpreter',
    run: probe({ version: [3, 9, 6], missing: [] }),
    expected: /is Python 3\.9\.6; .*3\.11 or newer/u,
  },
  {
    name: 'missing modules',
    run: probe({ version: [3, 12, 1], missing: ['jsonschema', 'PIL'] }),
    expected: /jsonschema and PIL/u,
  },
  {
    name: 'a missing interpreter',
    run: () => ({ error: Object.assign(new Error('spawn'), { code: 'ENOENT' }) }),
    expected: /not found/u,
  },
  {
    name: 'a crashing interpreter',
    run: () => ({ status: 1, stdout: '', stderr: 'Traceback\n  boom\n' }),
    expected: /status 1/u,
  },
  {
    name: 'a garbled answer',
    run: () => ({ status: 0, stdout: 'hello\n', stderr: '' }),
    expected: /version probe/u,
  },
];

await test('every refusal is one line that cites requirements-dev.txt', () => {
  for (const { name, run, expected } of refusals) {
    const result = checkPythonEnvironment(interpreter, run);
    assert.equal(result.ok, false, name);
    assert.match(result.message, expected, name);
    assert.match(result.message, /requirements-dev\.txt/u, name);
    assert.doesNotMatch(result.message, /\n/u, name);
  }
});

await test(
  'validate-local stops on one line before any check when Python is too old',
  { skip: process.platform === 'win32' },
  async () => {
    const directory = await mkdtemp(join(tmpdir(), 'python-environment-'));
    try {
      const fake = join(directory, 'python');
      await writeFile(fake, '#!/bin/sh\nprintf \'{"version": [3, 9, 6], "missing": ["PIL"]}\\n\'\n');
      await chmod(fake, 0o755);
      const result = spawnSync(process.execPath, ['scripts/validate-local.mjs'], {
        cwd: repositoryRoot,
        encoding: 'utf8',
        env: { ...process.env, INFINITE_VIEWER_PYTHON: fake },
      });
      assert.equal(result.status, 1);
      assert.equal(result.stdout, '');
      assert.match(
        result.stderr,
        /^Python check failed: INFINITE_VIEWER_PYTHON is Python 3\.9\.6; .*requirements-dev\.txt\.\n$/u,
      );
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  },
);
