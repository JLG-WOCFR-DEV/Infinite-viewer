import { spawn } from 'node:child_process';
import { access, mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { waitForProcessExit } from './native-process-lifecycle.mjs';
import { desktopDriverEnvironment, findAvailableDesktopDriverPort } from './desktop-e2e-runtime.mjs';
import { prepareMacosE2eApp, stopMacosE2eAppProcesses } from './macos-e2e-app.mjs';
import { assertDesktopSessionAvailable } from './desktop-session.mjs';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repositoryRoot = resolve(e2eRoot, '../..');
const wdioCli = resolve(repositoryRoot, 'node_modules/@wdio/cli/bin/wdio.js');
const configPath = resolve(e2eRoot, 'wdio.desktop-restart.conf.ts');
const sqliteSuffixes = ['', '-journal', '-wal', '-shm'];

async function runPhase(
  phase,
  libraryPath,
  statePath,
  canonicalWorkerPath,
  compatibilityWorkerPath,
  profileRoot,
) {
  await assertDesktopSessionAvailable();
  const driverPort = await findAvailableDesktopDriverPort();
  return new Promise((resolvePhase, rejectPhase) => {
    const child = spawn(process.execPath, [wdioCli, 'run', configPath], {
      cwd: e2eRoot,
      env: {
        ...desktopDriverEnvironment(driverPort),
        INFINITE_VIEWER_RESTART_PHASE: phase,
        INFINITE_VIEWER_RESTART_LIBRARY: libraryPath,
        INFINITE_VIEWER_RESTART_STATE: statePath,
        INFINITE_VIEWER_MEDIA_WORKER_PATH: canonicalWorkerPath,
        INFINITE_VIEWER_TEST_PROFILE_ROOT: profileRoot,
        ATLAS_MEDIA_WORKER_PATH: compatibilityWorkerPath,
      },
      stdio: 'inherit',
    });
    child.once('error', rejectPhase);
    child.once('exit', (code, signal) => {
      if (code === 0) resolvePhase();
      else
        rejectPhase(
          new Error(`Desktop restart ${phase} phase failed: code=${String(code)}, signal=${signal}`),
        );
    });
  });
}

function isMissing(error) {
  return typeof error === 'object' && error !== null && Reflect.get(error, 'code') === 'ENOENT';
}

async function fileExists(path) {
  try {
    await access(path);
    return true;
  } catch (error) {
    if (isMissing(error)) return false;
    throw error;
  }
}

async function recordedProcessId(statePath) {
  const parsed = JSON.parse(await readFile(statePath, 'utf8'));
  const processId = Reflect.get(parsed ?? {}, 'processId');
  if (!Number.isInteger(processId) || processId <= 0) {
    throw new TypeError(`Restart state did not record a valid process identifier: ${String(processId)}`);
  }
  return processId;
}

async function moveIfPresent(source, target) {
  try {
    await rename(source, target);
    return true;
  } catch (error) {
    if (isMissing(error)) return false;
    throw error;
  }
}

async function stageLegacyCatalog(catalogDirectory, backupDirectory, transition) {
  transition.started = true;
  await mkdir(backupDirectory);
  const canonical = join(catalogDirectory, 'infinite-viewer.sqlite3');
  const legacy = join(catalogDirectory, 'atlas.sqlite3');
  for (const suffix of sqliteSuffixes) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- SQLite sidecars must move with their database in order.
    if (await moveIfPresent(`${legacy}${suffix}`, join(backupDirectory, `atlas.sqlite3${suffix}`))) {
      transition.originalLegacySuffixes.push(suffix);
    }
  }
  let databaseMoved = false;
  for (const suffix of sqliteSuffixes) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- SQLite sidecars must move with their database in order.
    const moved = await moveIfPresent(`${canonical}${suffix}`, `${legacy}${suffix}`);
    if (suffix === '') databaseMoved = moved;
  }
  if (!databaseMoved) throw new Error(`Restart seed did not create the canonical catalogue: ${canonical}`);
}

async function restorePreviousLegacyCatalog(catalogDirectory, backupDirectory, transition) {
  if (!transition.started) return;
  const canonical = join(catalogDirectory, 'infinite-viewer.sqlite3');
  const legacy = join(catalogDirectory, 'atlas.sqlite3');
  const migrated = await fileExists(canonical);
  for (const suffix of sqliteSuffixes) {
    if (migrated) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Cleanup is bounded to four exact E2E catalogue files.
      await rm(`${legacy}${suffix}`, { force: true });
    } else {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Recovery preserves the seeded catalogue if verification failed before migration.
      await moveIfPresent(`${legacy}${suffix}`, `${canonical}${suffix}`);
    }
  }
  for (const suffix of transition.originalLegacySuffixes) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Restore is bounded to the exact legacy files moved above.
    await moveIfPresent(join(backupDirectory, `atlas.sqlite3${suffix}`), `${legacy}${suffix}`);
  }
}

const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-restart-'));
const profileRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-profile-restart-'));
const libraryPath = join(fixtureRoot, 'library');
const statePath = join(fixtureRoot, 'state.json');
const backupDirectory = join(fixtureRoot, 'legacy-catalog-backup');
const catalogDirectory = join(profileRoot, 'app-data', 'catalog');
const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
if (!configuredBinary) throw new Error('INFINITE_VIEWER_E2E_BINARY is required.');
const desktopBinaryPath = resolve(repositoryRoot, configuredBinary);
const expectedDesktopBinary = process.platform === 'win32' ? 'infinite-viewer.exe' : 'infinite-viewer';
if (basename(desktopBinaryPath) !== expectedDesktopBinary) {
  throw new Error(`Restart E2E requires the canonical desktop binary ${expectedDesktopBinary}.`);
}
const canonicalWorkerName =
  process.platform === 'win32' ? 'infinite-viewer-media-worker.exe' : 'infinite-viewer-media-worker';
const canonicalWorkerPath = join(dirname(desktopBinaryPath), canonicalWorkerName);
const compatibilityWorkerPath = join(fixtureRoot, 'missing-atlas-media-worker');
const catalogTransition = { started: false, originalLegacySuffixes: [] };
try {
  await access(canonicalWorkerPath);
  await stopMacosE2eAppProcesses(repositoryRoot);
  const macosAppBundle = await prepareMacosE2eApp(repositoryRoot, desktopBinaryPath);
  if (macosAppBundle) process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'] = macosAppBundle;
  await mkdir(libraryPath);
  await writeFile(
    join(libraryPath, 'restart.png'),
    Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    ),
  );
  await runPhase('seed', libraryPath, statePath, canonicalWorkerPath, compatibilityWorkerPath, profileRoot);
  await waitForProcessExit(await recordedProcessId(statePath), { phase: 'restart seed' });
  await stageLegacyCatalog(catalogDirectory, backupDirectory, catalogTransition);
  await runPhase('verify', libraryPath, statePath, canonicalWorkerPath, compatibilityWorkerPath, profileRoot);
  await waitForProcessExit(await recordedProcessId(statePath), { phase: 'restart verify' });
  await access(join(catalogDirectory, 'infinite-viewer.sqlite3'));
  await access(join(catalogDirectory, 'atlas.sqlite3'));
} finally {
  try {
    await stopMacosE2eAppProcesses(repositoryRoot);
  } finally {
    try {
      await restorePreviousLegacyCatalog(catalogDirectory, backupDirectory, catalogTransition);
    } finally {
      await Promise.all([
        rm(fixtureRoot, { recursive: true, force: true }),
        rm(profileRoot, { recursive: true, force: true }),
      ]);
    }
  }
}
