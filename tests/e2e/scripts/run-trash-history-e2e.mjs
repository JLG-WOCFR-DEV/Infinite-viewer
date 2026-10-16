import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { spawn } from 'node:child_process';
import { mkdtemp, rm, mkdir, readFile, rename } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { prepareMacosE2eApp, stopMacosE2eAppProcesses } from './macos-e2e-app.mjs';
import { desktopDriverEnvironment, findAvailableDesktopDriverPort } from './desktop-e2e-runtime.mjs';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repositoryRoot = resolve(e2eRoot, '../..');
const wdioCli = resolve(repositoryRoot, 'node_modules/@wdio/cli/bin/wdio.js');
const configPath = resolve(e2eRoot, 'wdio.desktop.conf.ts');
const profileRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-profile-'));
const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
if (!configuredBinary) throw new Error('INFINITE_VIEWER_E2E_BINARY is required.');
await stopMacosE2eAppProcesses(repositoryRoot);
const macosAppBundle = await prepareMacosE2eApp(repositoryRoot, resolve(repositoryRoot, configuredBinary));
if (macosAppBundle) process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'] = macosAppBundle;
const seedRoot = join(profileRoot, 'app-data', 'catalog');
await mkdir(seedRoot, { recursive: true });
const seedBinary = process.env['INFINITE_VIEWER_E2E_TRASH_SEED_EXECUTABLE'];
if (!seedBinary || !resolve(seedBinary).startsWith(join(repositoryRoot, 'target', 'debug', 'deps') + '/'))
  throw new Error('A current owned native test executable is required.');
const seed = spawn(
  seedBinary,
  ['--exact', 'trash_journal_host::tests::native_crash_child', '--ignored', '--nocapture'],
  {
    cwd: repositoryRoot,
    env: { ...process.env, IV_OWNED_TRASH_CRASH_ROOT: seedRoot, IV_OWNED_TRASH_CRASH_STAGE: '3' },
    stdio: 'ignore',
  },
);
const seedExit = once(seed, 'exit');
try {
  const deadline = Date.now() + 60_000;
  let prepared = false;
  while (Date.now() < deadline && seed.exitCode === null && seed.signalCode === null) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Observe only this owned child's boundary marker.
    const marker = await readFile(join(seedRoot, 'owned-boundary.txt')).catch(() => null);
    if (marker?.[0] === 3) {
      prepared = true;
      break;
    }
    // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded marker polling before the UI launch.
    await delay(50);
  }
  if (!prepared) throw new Error('Native receipt fixture did not reach its persisted boundary.');
} finally {
  seed.kill('SIGKILL');
  await seedExit;
}
for (const suffix of ['', '-wal', '-shm']) {
  // oxlint-disable-next-line eslint/no-await-in-loop -- Move the owned database and its recovery sidecars together.
  await rename(
    join(seedRoot, `catalog.sqlite3${suffix}`),
    join(seedRoot, `infinite-viewer.sqlite3${suffix}`),
  ).catch((error) => {
    if (suffix === '' || error.code !== 'ENOENT') throw error;
  });
}
process.env['INFINITE_VIEWER_E2E_SPEC'] = './specs/desktop/trash-history.e2e.ts';
process.env['INFINITE_VIEWER_E2E_TRASH_HISTORY_ROOT'] = seedRoot;
const driverPort = await findAvailableDesktopDriverPort();

function runWdio() {
  return new Promise((resolveRun, rejectRun) => {
    const child = spawn(process.execPath, [wdioCli, 'run', configPath, ...process.argv.slice(2)], {
      cwd: e2eRoot,
      env: {
        ...desktopDriverEnvironment(driverPort),
        INFINITE_VIEWER_TEST_PROFILE_ROOT: profileRoot,
      },
      stdio: 'inherit',
    });
    child.once('error', rejectRun);
    child.once('exit', (code, signal) => resolveRun({ code, signal }));
  });
}

try {
  const result = await runWdio();
  if (result.code !== 0) {
    process.exitCode = result.code ?? 1;
    if (result.signal) console.error(`Desktop E2E runner stopped by ${result.signal}.`);
  }
} finally {
  try {
    await stopMacosE2eAppProcesses(repositoryRoot);
  } finally {
    if (process.exitCode === undefined || process.exitCode === 0)
      await rm(profileRoot, { recursive: true, force: true });
    else console.warn('The owned history profile is preserved after failure.');
  }
}
