import { spawn } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { basename, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { prepareMacosE2eApp, stopMacosE2eAppProcesses } from './macos-e2e-app.mjs';
import { desktopDriverEnvironment, findAvailableDesktopDriverPort } from './desktop-e2e-runtime.mjs';
import { runWithIsolatedDesktopProfiles } from './desktop-isolated-profiles.mjs';
import { desktopSpecSelection, discoverDesktopSpecs } from './desktop-specs.mjs';
import { assertDesktopSessionAvailable } from './desktop-session.mjs';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repositoryRoot = resolve(e2eRoot, '../..');
const wdioCli = resolve(repositoryRoot, 'node_modules/@wdio/cli/bin/wdio.js');
const configPath = resolve(e2eRoot, 'wdio.desktop.conf.ts');
const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
if (!configuredBinary) throw new Error('INFINITE_VIEWER_E2E_BINARY is required.');
const { selectors, wdioArgs } = desktopSpecSelection(process.argv.slice(2));
const specs = await discoverDesktopSpecs(e2eRoot, selectors);
const startedAt = new Date().toISOString();
const destination = resolve(e2eRoot, 'artifacts/desktop/suite', startedAt.replaceAll(/[:.]/gu, '-'));
await mkdir(destination, { recursive: true });
await stopMacosE2eAppProcesses(repositoryRoot);
const macosAppBundle = await prepareMacosE2eApp(repositoryRoot, resolve(repositoryRoot, configuredBinary));
if (macosAppBundle) process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'] = macosAppBundle;

async function runWdio(spec, profileRoot) {
  await assertDesktopSessionAvailable();
  const driverPort = await findAvailableDesktopDriverPort();
  const logDirectory = resolve(destination, basename(spec), 'logs');
  await mkdir(logDirectory, { recursive: true });
  return new Promise((resolveRun) => {
    const child = spawn(
      process.execPath,
      [wdioCli, 'run', configPath, ...wdioArgs, '--outputDir', logDirectory],
      {
        cwd: e2eRoot,
        env: {
          ...desktopDriverEnvironment(driverPort),
          INFINITE_VIEWER_E2E_SPEC: spec,
          INFINITE_VIEWER_TEST_PROFILE_ROOT: profileRoot,
        },
        stdio: 'inherit',
      },
    );
    child.once('error', () => resolveRun({ code: null, signal: null, launchFailed: true }));
    child.once('exit', (code, signal) => resolveRun({ code, signal, launchFailed: false }));
  });
}

const report = await runWithIsolatedDesktopProfiles(specs, async (spec, profileRoot) => {
  try {
    return await runWdio(spec, profileRoot);
  } finally {
    // WebDriver captures its app environment in the launcher, before workers start.
    // A separate WDIO invocation is required to switch the application's catalogue.
    await stopMacosE2eAppProcesses(repositoryRoot);
  }
});
await writeFile(
  resolve(destination, 'summary.json'),
  `${JSON.stringify({ startedAt, completedAt: new Date().toISOString(), ...report }, null, 2)}\n`,
  { flag: 'wx' },
);
process.exitCode = report.passed ? 0 : 1;
