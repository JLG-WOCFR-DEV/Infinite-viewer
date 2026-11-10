// Drives scripts/setup-worktree.sh against a throwaway repository with a fake .venv interpreter.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmod, copyFile, lstat, mkdir, mkdtemp, readlink, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const repositoryRoot = resolve(fileURLToPath(new URL('../', import.meta.url)));
const workspaces = ['apps/desktop', 'packages/ui', 'packages/contracts', 'tests/e2e'];
const cleanEnvironment = Object.fromEntries(
  Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')),
);
const goodPython = '#!/bin/sh\nprintf \'{"version": [3, 12, 13], "missing": []}\\n\'\n';
const oldPython = '#!/bin/sh\nprintf \'{"version": [3, 9, 6], "missing": []}\\n\'\n';
const bareModulesPython =
  '#!/bin/sh\nprintf \'{"version": [3, 12, 13], "missing": ["jsonschema", "PIL"]}\\n\'\n';

await test(
  'setup-worktree.sh links, refuses and reports on one line',
  { skip: process.platform === 'win32' },
  async (t) => {
    const directory = await realpath(await mkdtemp(join(tmpdir(), 'setup-worktree-')));
    t.after(() => rm(directory, { recursive: true, force: true }));
    const main = join(directory, 'main');
    await mkdir(join(main, 'scripts'), { recursive: true });
    await Promise.all([
      ...['setup-worktree.sh', 'python-environment.mjs'].map((name) =>
        copyFile(join(repositoryRoot, 'scripts', name), join(main, 'scripts', name)),
      ),
      writeFile(join(main, 'package-lock.json'), '{"lockfileVersion": 3}\n'),
      ...workspaces.map(async (workspace) => {
        await mkdir(join(main, workspace), { recursive: true });
        await writeFile(join(main, workspace, 'package.json'), '{}\n');
      }),
    ]);
    git(main, 'init', '-q');
    git(main, 'add', '.');
    git(main, 'commit', '-q', '-m', 'fixture');
    // The main checkout has every node_modules except packages/contracts, to prove a missing source is skipped.
    const linked = ['.', 'apps/desktop', 'packages/ui', 'tests/e2e'];
    await Promise.all(
      linked.map((relative) => mkdir(join(main, relative, 'node_modules'), { recursive: true })),
    );
    const python = join(main, '.venv/bin/python');
    const installPython = async (body) => {
      await mkdir(join(main, '.venv/bin'), { recursive: true });
      await writeFile(python, body);
      await chmod(python, 0o755);
    };
    const worktree = async (name) => {
      const path = join(directory, name);
      git(main, 'worktree', 'add', '-q', '--detach', path);
      return path;
    };

    await installPython(goodPython);
    const ready = await worktree('ready');
    const first = setup(ready);
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /linked {3}node_modules\n/u);
    assert.match(
      first.stdout,
      /skipped {2}packages\/contracts\/node_modules \(the main repository has none\)/u,
    );
    assert.match(first.stdout, /Python 3\.12\.13 \(main repository \.venv\)/u);
    assert.match(first.stdout, /npm run verify:local -- --profile fast\n$/u);
    await Promise.all(
      linked.map(async (relative) => {
        const link = join(ready, relative, 'node_modules');
        assert.equal((await lstat(link)).isSymbolicLink(), true, `${relative} must be linked`);
        assert.equal(await readlink(link), join(main, relative, 'node_modules'));
      }),
    );
    await assert.rejects(lstat(join(ready, 'packages/contracts/node_modules')));

    const second = setup(ready);
    assert.equal(second.status, 0, second.stderr);
    assert.doesNotMatch(second.stdout, /linked/u);
    assert.match(second.stdout, /kept {5}tests\/e2e\/node_modules \(already present\)/u);

    const expectRefusal = async (name, body, expected) => {
      await installPython(body);
      const checkout = await worktree(name);
      const result = setup(checkout);
      assert.equal(result.status, 1, name);
      assertOneLine(result.stderr, expected);
      await assert.rejects(lstat(join(checkout, 'node_modules')), `${name} must link nothing`);
    };
    await expectRefusal('old-python', oldPython, /Python 3\.9\.6; .*3\.11 or newer.*requirements-dev\.txt/u);
    await expectRefusal(
      'missing-modules',
      bareModulesPython,
      /cannot import jsonschema and PIL; install requirements-dev\.txt/u,
    );

    await rm(join(main, '.venv'), { recursive: true });
    const noVenv = await worktree('no-venv');
    assertOneLine(setup(noVenv).stderr, /has no \.venv; .*requirements-dev\.txt/u);

    await installPython(goodPython);
    const drifted = await worktree('drifted');
    await writeFile(join(drifted, 'package-lock.json'), '{"lockfileVersion": 2}\n');
    const refused = setup(drifted);
    assert.equal(refused.status, 1);
    assertOneLine(refused.stderr, /package-lock\.json differs/u);
    await assert.rejects(lstat(join(drifted, 'node_modules')));
  },
);

function setup(checkout) {
  return spawnSync('sh', [join(checkout, 'scripts/setup-worktree.sh')], {
    cwd: directoryOutside(checkout),
    encoding: 'utf8',
    env: cleanEnvironment,
  });
}

// Runs from the parent folder to prove the script finds its checkout from its own path.
function directoryOutside(checkout) {
  return resolve(checkout, '..');
}

function assertOneLine(output, expected) {
  assert.match(output, /^setup-worktree: [^\n]+\n$/u);
  assert.match(output, expected);
}

function git(cwd, ...args) {
  const result = spawnSync(
    'git',
    [
      '-c',
      'user.name=fixture',
      '-c',
      'user.email=fixture@example.invalid',
      '-c',
      'commit.gpgsign=false',
      ...args,
    ],
    { cwd, encoding: 'utf8', env: cleanEnvironment },
  );
  assert.equal(result.status, 0, result.stderr);
}
