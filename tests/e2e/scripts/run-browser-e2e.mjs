import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { readFile, rm } from 'node:fs/promises';
import { setTimeout as delay } from 'node:timers/promises';

import { browserTestCount, pruneIncompleteChromedriverCache } from '../browser-e2e-support.mjs';

const repositoryRoot = fileURLToPath(new URL('../../../', import.meta.url));
const junitReportPath = fileURLToPath(new URL('../artifacts/browser/junit.xml', import.meta.url));
const chromedriverCachePath = fileURLToPath(new URL('../.cache/wdio/chromedriver', import.meta.url));
const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
await Promise.all([
  rm(junitReportPath, { force: true }),
  pruneIncompleteChromedriverCache(chromedriverCachePath),
]);
const server = spawn(
  npm,
  ['run', 'dev', '--workspace', '@atlas/desktop', '--', '--host', '127.0.0.1', '--mode', 'e2e'],
  {
    cwd: repositoryRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, CI: '1' },
  },
);
server.stdout.pipe(process.stdout);
server.stderr.pipe(process.stderr);

let exitCode = 1;
try {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      // oxlint-disable-next-line eslint/no-await-in-loop -- This bounded loop polls a server that starts asynchronously.
      const response = await fetch('http://127.0.0.1:1420', { signal: AbortSignal.timeout(1_000) });
      if (response.ok) break;
    } catch {}
    if (server.exitCode !== null) throw new Error(`Vite exited with code ${server.exitCode}`);
    // oxlint-disable-next-line eslint/no-await-in-loop -- Backoff prevents a busy readiness loop.
    await delay(250);
    if (attempt === 79) throw new Error('Vite did not become ready within 20 seconds');
  }
  const runner = spawn(npm, ['exec', '--', 'wdio', 'run', 'wdio.browser.conf.ts'], {
    cwd: fileURLToPath(new URL('../', import.meta.url)),
    stdio: 'inherit',
    env: process.env,
  });
  exitCode = await new Promise((resolve) => runner.once('exit', (code) => resolve(code ?? 1)));
  if (exitCode === 0) {
    const junitReport = await readFile(junitReportPath, 'utf8').catch(() => '');
    if (browserTestCount(junitReport) === 0) {
      console.error('Browser E2E produced no fresh JUnit evidence; treating the run as failed.');
      exitCode = 1;
    }
  }
} finally {
  server.kill('SIGTERM');
  await delay(250);
  if (server.exitCode === null) server.kill('SIGKILL');
}
process.exitCode = exitCode;
