import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-toml-scope-'));

function checkFormat() {
  const result = spawnSync('taplo', ['fmt', '--check'], { cwd: fixtureRoot, encoding: 'utf8' });
  if (result.error) throw result.error;
  assert.equal(result.signal, null, 'Taplo must complete without a signal');
  assert.notEqual(result.status, null, 'Taplo must return an exit code');
  return result;
}

try {
  const cacheDirectory = join(fixtureRoot, '.cache', 'quality-tools');
  const sourceDirectory = join(fixtureRoot, 'crates', 'fixture');
  const nestedBuildDirectory = join(fixtureRoot, 'third_party', 'driver', 'target', 'debug', 'build');
  const worktreeDirectory = join(fixtureRoot, '.claude', 'worktrees', 'other-branch');
  const manifestPath = join(sourceDirectory, 'Cargo.toml');
  await Promise.all([
    copyFile(new URL('../.taplo.toml', import.meta.url), join(fixtureRoot, '.taplo.toml')),
    mkdir(cacheDirectory, { recursive: true }),
    mkdir(sourceDirectory, { recursive: true }),
    mkdir(nestedBuildDirectory, { recursive: true }),
    mkdir(worktreeDirectory, { recursive: true }),
  ]);
  await Promise.all([
    writeFile(join(cacheDirectory, '.crates.toml'), '[v1]\n"quality-tool" = ["quality-tool"]\n'),
    writeFile(manifestPath, '[package]\nname = "fixture"\nversion = "0.0.1"\n'),
    writeFile(join(nestedBuildDirectory, 'generated.toml'), '[generated]\npermission="test"\n'),
    writeFile(join(worktreeDirectory, 'Cargo.toml'), '[package]\nname="other-branch"\n'),
  ]);

  const cachedMetadata = checkFormat();
  assert.equal(
    cachedMetadata.status,
    0,
    `Generated metadata and other worktrees must not participate in repository formatting: ${cachedMetadata.stderr}`,
  );

  await writeFile(manifestPath, '[package]\nname="fixture"\nversion="0.0.1"\n');
  const unformattedSource = checkFormat();
  assert.notEqual(unformattedSource.status, 0, 'An unformatted workspace manifest must still fail');
  assert.match(unformattedSource.stderr, /Cargo\.toml/u, 'The failure must identify the owned manifest');
  console.log(
    'TOML scope validated: generated tool caches and other worktrees excluded; workspace manifests remain enforced.',
  );
} finally {
  await rm(fixtureRoot, { recursive: true, force: true });
}
