import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';

const root = resolve(import.meta.dirname, '../..');
let directory;
let executable;

beforeAll(async () => {
  const artifacts = join(root, 'artifacts/production-build-policy-tests');
  await mkdir(artifacts, { recursive: true });
  directory = await mkdtemp(join(artifacts, 'native-'));
  const stub = join(directory, 'tauri-build-stub.rs');
  const library = join(directory, 'libtauri_build.rlib');
  executable = join(directory, process.platform === 'win32' ? 'build-policy.exe' : 'build-policy');
  await writeFile(stub, 'pub fn build() { println!("TAURI_BUILD_REACHED"); }\n');
  for (const args of [
    ['--edition=2024', '--crate-name', 'tauri_build', '--crate-type', 'lib', stub, '-o', library],
    [
      '--edition=2024',
      join(root, 'apps/desktop/src-tauri/build.rs'),
      '--extern',
      `tauri_build=${library}`,
      '-o',
      executable,
    ],
  ]) {
    const result = spawnSync('rustc', args, { encoding: 'utf8', timeout: 30_000 });
    if (result.status !== 0) throw new Error(`Native build entry fixture did not compile: ${result.stderr}`);
  }
}, 60_000);

afterAll(async () => {
  if (directory) await rm(directory, { recursive: true, force: true });
});

function run(overrides) {
  const environment = { ...process.env };
  for (const key of [
    'INFINITE_VIEWER_DISTRIBUTION_BUILD',
    'CARGO_FEATURE_E2E',
    'CARGO_CFG_DEBUG_ASSERTIONS',
  ]) {
    delete environment[key];
  }
  return spawnSync(executable, [], {
    encoding: 'utf8',
    timeout: 5_000,
    env: { ...environment, PROFILE: 'release', OPT_LEVEL: '3', ...overrides },
  });
}

describe('actual native distribution build entry point', () => {
  it('reaches Tauri for an optimized distribution without test controls', () => {
    const result = run({ INFINITE_VIEWER_DISTRIBUTION_BUILD: '1' });
    expect(result.status).toBe(0);
    expect(result.stdout).toContain('TAURI_BUILD_REACHED');
  });

  it.each([
    { CARGO_FEATURE_E2E: '1' },
    { PROFILE: 'debug' },
    { OPT_LEVEL: '0' },
    { CARGO_CFG_DEBUG_ASSERTIONS: '' },
    { INFINITE_VIEWER_DISTRIBUTION_BUILD: '0' },
  ])('rejects unsafe distribution inputs before invoking Tauri: %j', (overrides) => {
    const result = run({ INFINITE_VIEWER_DISTRIBUTION_BUILD: '1', ...overrides });
    expect(result.status).toBe(1);
    expect(result.stdout).not.toContain('TAURI_BUILD_REACHED');
  });

  it('keeps ordinary debug and optimized E2E qualification available without a distribution request', () => {
    for (const profile of ['debug', 'release']) {
      const result = run({ PROFILE: profile, CARGO_FEATURE_E2E: '1' });
      expect(result.status).toBe(0);
      expect(result.stdout).toContain('TAURI_BUILD_REACHED');
    }
  });
});
