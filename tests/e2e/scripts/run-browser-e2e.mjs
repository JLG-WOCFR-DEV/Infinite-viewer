import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { startWebDriver } from '@wdio/utils/node';

import {
  browserE2EPort,
  chromeDriverPortFromOutput,
  collectJunitReports,
  pruneIncompleteChromedriverCache,
  removeJunitReports,
  sumBrowserTestCounts,
} from '../browser-e2e-support.mjs';

const desktopRoot = fileURLToPath(new URL('../../../apps/desktop/', import.meta.url));
const browserArtifactRoot = fileURLToPath(new URL('../artifacts/browser', import.meta.url));
const chromedriverCachePath = fileURLToPath(new URL('../.cache/wdio/chromedriver', import.meta.url));
const viteCli = fileURLToPath(new URL('../../../node_modules/vite/bin/vite.js', import.meta.url));
const wdioCli = fileURLToPath(new URL('../../../node_modules/@wdio/cli/bin/wdio.js', import.meta.url));
const port = browserE2EPort();
const baseUrl = `http://127.0.0.1:${port}`;

async function stopOwnedProcess(process, phase) {
  if (process.exitCode !== null || process.signalCode !== null) return;
  const gracefulExit = once(process, 'exit').then(() => true);
  process.kill('SIGTERM');
  const exited = await Promise.race([gracefulExit, delay(2_000).then(() => false)]);
  if (exited) return;
  if (process.exitCode !== null || process.signalCode !== null) return;
  const forcedExit = once(process, 'exit');
  process.kill('SIGKILL');
  await Promise.race([
    forcedExit,
    delay(2_000).then(() => {
      throw new Error(`${phase} did not exit after SIGKILL`);
    }),
  ]);
}

async function startBrowserDriver() {
  const setupOptions = {
    capabilities: {
      browserName: 'chrome',
      'goog:chromeOptions': { args: ['--headless=new', '--disable-gpu', '--no-sandbox'] },
    },
    cacheDir: fileURLToPath(new URL('../.cache/wdio/', import.meta.url)),
    logLevel: 'warn',
  };
  const setupDriver = await startWebDriver(setupOptions);
  if (!setupDriver?.spawnfile) throw new Error('WebdriverIO did not resolve a ChromeDriver executable');
  const executable = setupDriver.spawnfile;
  const chromeBinary = setupOptions.capabilities['goog:chromeOptions'].binary;
  await stopOwnedProcess(setupDriver, 'ChromeDriver setup probe');
  if (typeof chromeBinary !== 'string' || chromeBinary.length === 0) {
    throw new Error('WebdriverIO did not resolve a Chrome executable');
  }

  const driver = spawn(executable, ['--port=0', '--allowed-origins=*', '--allowed-ips=127.0.0.1'], {
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, NODE_OPTIONS: '' },
  });
  let output = '';
  const driverPort = await new Promise((resolve, reject) => {
    const timeout = setTimeout(() => {
      reject(new Error(`ChromeDriver did not publish an allocated port within 10 seconds:\n${output}`));
    }, 10_000);
    const consume = (chunk) => {
      output += chunk.toString();
      const allocatedPort = chromeDriverPortFromOutput(output);
      if (!allocatedPort) return;
      clearTimeout(timeout);
      resolve(allocatedPort);
    };
    driver.stdout.on('data', consume);
    driver.stderr.on('data', consume);
    driver.once('error', (error) => {
      clearTimeout(timeout);
      reject(error);
    });
    driver.once('exit', (code, signal) => {
      clearTimeout(timeout);
      reject(
        new Error(
          `ChromeDriver exited before readiness (code=${String(code)}, signal=${String(signal)}):\n${output}`,
        ),
      );
    });
  }).catch(async (error) => {
    await stopOwnedProcess(driver, 'ChromeDriver');
    throw error;
  });

  const statusResponse = await fetch(`http://127.0.0.1:${driverPort}/status`, {
    signal: AbortSignal.timeout(2_000),
  }).catch(async (error) => {
    await stopOwnedProcess(driver, 'ChromeDriver');
    throw error;
  });
  const status = await statusResponse.json().catch(() => null);
  if (!statusResponse.ok || status?.value?.ready !== true) {
    await stopOwnedProcess(driver, 'ChromeDriver');
    throw new Error(`ChromeDriver readiness check failed on port ${driverPort}`);
  }
  return { chromeBinary, driver, driverPort };
}

await Promise.all([
  removeJunitReports(browserArtifactRoot),
  pruneIncompleteChromedriverCache(chromedriverCachePath),
]);
const { chromeBinary, driver, driverPort } = await startBrowserDriver();
const runnerEnv = {
  ...process.env,
  CI: '1',
  INFINITE_VIEWER_E2E_CHROME_BINARY: chromeBinary,
  INFINITE_VIEWER_E2E_DRIVER_PORT: String(driverPort),
  INFINITE_VIEWER_E2E_PORT: String(port),
};
const server = spawn(
  process.execPath,
  [viteCli, '--host', '127.0.0.1', '--port', String(port), '--mode', 'e2e'],
  {
    cwd: desktopRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
    env: runnerEnv,
  },
);
server.stdout.pipe(process.stdout);
server.stderr.pipe(process.stderr);

let exitCode = 1;
try {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      // oxlint-disable-next-line eslint/no-await-in-loop -- This bounded loop polls a server that starts asynchronously.
      const response = await fetch(baseUrl, { signal: AbortSignal.timeout(1_000) });
      if (response.ok) break;
    } catch {}
    if (server.exitCode !== null) throw new Error(`Vite exited with code ${server.exitCode}`);
    // oxlint-disable-next-line eslint/no-await-in-loop -- Backoff prevents a busy readiness loop.
    await delay(250);
    if (attempt === 79) throw new Error('Vite did not become ready within 20 seconds');
  }
  const runner = spawn(process.execPath, [wdioCli, 'run', 'wdio.browser.conf.ts'], {
    cwd: fileURLToPath(new URL('../', import.meta.url)),
    stdio: 'inherit',
    env: runnerEnv,
  });
  exitCode = await new Promise((resolve) => runner.once('exit', (code) => resolve(code ?? 1)));
  if (exitCode === 0) {
    const { files, reports } = await collectJunitReports(browserArtifactRoot);
    if (files.length < 2 || sumBrowserTestCounts(reports) === 0) {
      console.error(
        `Browser E2E produced incomplete JUnit evidence (files=${files.join(', ') || 'none'}); treating the run as failed.`,
      );
      exitCode = 1;
    }
  }
} finally {
  await Promise.all([
    stopOwnedProcess(server, 'Vite browser E2E server'),
    stopOwnedProcess(driver, 'ChromeDriver'),
  ]);
}
process.exitCode = exitCode;
