import { spawn } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { desktopDriverEnvironment, findAvailableDesktopDriverPort } from './desktop-e2e-runtime.mjs';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repositoryRoot = resolve(e2eRoot, '../..');
const wdioCli = resolve(repositoryRoot, 'node_modules/@wdio/cli/bin/wdio.js');
const configPath = process.argv[2];
if (!configPath) throw new Error('A WebdriverIO config path is required.');
const driverPort = await findAvailableDesktopDriverPort();

const child = spawn(process.execPath, [wdioCli, 'run', configPath, ...process.argv.slice(3)], {
  cwd: e2eRoot,
  env: desktopDriverEnvironment(driverPort),
  stdio: 'inherit',
});
const result = await new Promise((resolveRun, rejectRun) => {
  child.once('error', rejectRun);
  child.once('exit', (code, signal) => resolveRun({ code, signal }));
});
if (result.signal) console.error(`Desktop E2E runner stopped by ${result.signal}.`);
process.exitCode = result.code ?? 1;
