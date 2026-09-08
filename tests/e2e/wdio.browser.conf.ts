import { mkdir } from 'node:fs/promises';

import { browserDriverPort, browserE2EPort } from './browser-e2e-support.mjs';
import { sanitizeE2EArtifacts } from './desktop-e2e-support';
import PerSpecJunitReporter from './junit-per-spec-reporter';

interface BrowserLogEntry {
  readonly level?: string;
  readonly message?: string;
}

export const chromeCapabilities: WebdriverIO.Capabilities & {
  readonly 'goog:loggingPrefs': { readonly browser: 'ALL' };
  readonly 'goog:chromeOptions': { readonly args: ReadonlyArray<string> };
  readonly 'wdio:enforceWebDriverClassic': true;
} = {
  browserName: 'chrome',
  'goog:loggingPrefs': { browser: 'ALL' },
  'goog:chromeOptions': {
    args: ['--headless=new', '--disable-gpu', '--no-sandbox', '--window-size=1440,1000'],
    ...(process.env['INFINITE_VIEWER_E2E_CHROME_BINARY']
      ? { binary: process.env['INFINITE_VIEWER_E2E_CHROME_BINARY'] }
      : {}),
  },
  'wdio:enforceWebDriverClassic': true,
};

const configuredDriverPort = process.env['INFINITE_VIEWER_E2E_DRIVER_PORT'];
const remoteDriver = configuredDriverPort
  ? { hostname: '127.0.0.1', port: browserDriverPort(configuredDriverPort), path: '/' }
  : {};

export const config: WebdriverIO.Config = {
  runner: 'local',
  cacheDir: './.cache/wdio',
  specs: ['./specs/browser/**/*.e2e.ts'],
  maxInstances: 1,
  ...remoteDriver,
  capabilities: [chromeCapabilities],
  logLevel: 'warn',
  baseUrl: `http://127.0.0.1:${browserE2EPort()}`,
  waitforTimeout: 10_000,
  connectionRetryTimeout: 30_000,
  connectionRetryCount: 1,
  framework: 'mocha',
  reporters: ['spec', [PerSpecJunitReporter, { outputDir: './artifacts/browser' }]],
  mochaOpts: { ui: 'bdd', timeout: 30_000 },
  onComplete: async () => sanitizeE2EArtifacts(),
  afterTest: async function (test, _context, { passed }) {
    const consoleErrors = ((await browser.getLogs('browser')) as BrowserLogEntry[]).filter(
      ({ level }) => level === 'SEVERE',
    );
    if (!passed || consoleErrors.length > 0) {
      await mkdir('./artifacts/browser/screenshots', { recursive: true });
      const fileName = test.title.replaceAll(/[^a-zA-Z0-9_-]+/g, '-').replaceAll(/^-|-$/g, '');
      await browser.saveScreenshot(`./artifacts/browser/screenshots/${fileName || 'failure'}.png`);
    }
    if (consoleErrors.length > 0) {
      throw new Error(
        `Unexpected browser console errors: ${consoleErrors.map(({ message }) => message ?? 'unknown error').join(' | ')}`,
      );
    }
  },
};
