import { spawn } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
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
    await rm(profileRoot, { recursive: true, force: true });
  }
}
