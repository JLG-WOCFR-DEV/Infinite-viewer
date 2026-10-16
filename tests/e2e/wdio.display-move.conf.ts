import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import type { WdioTauriConfig } from '@wdio/native-types';

import {
  desktopArtifactRoot,
  desktopDriverPort,
  prepareDesktopArtifactDirectories,
  cleanupDesktopE2EAfterSession,
  resolveDesktopBinaryPath,
  sanitizeE2EArtifacts,
} from './desktop-e2e-support';

const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
if (!configuredBinary) {
  throw new Error('INFINITE_VIEWER_E2E_BINARY is required for the physical display-move proof.');
}
const appBinaryPath = resolveDesktopBinaryPath(configuredBinary);
if (!existsSync(appBinaryPath)) throw new Error(`Infinite Viewer binary does not exist: ${appBinaryPath}`);
if (process.platform !== 'win32') throw new Error('The physical display-move proof is Windows-only.');

export const config: WdioTauriConfig = {
  runner: 'local',
  specs: ['./specs/workstation/native-display-move.workstation.e2e.ts'],
  maxInstances: 1,
  capabilities: [
    {
      browserName: 'tauri',
      'tauri:options': { application: appBinaryPath },
    },
  ],
  logLevel: 'info',
  outputDir: resolve(desktopArtifactRoot, 'logs'),
  waitforTimeout: 15_000,
  connectionRetryTimeout: 45_000,
  connectionRetryCount: 1,
  framework: 'mocha',
  reporters: [
    'spec',
    ['junit', { outputDir: desktopArtifactRoot, outputFileFormat: () => 'display-move-junit.xml' }],
  ],
  services: [
    [
      '@wdio/tauri-service',
      {
        appBinaryPath,
        driverProvider: 'embedded',
        embeddedPort: desktopDriverPort(),
        captureBackendLogs: true,
        captureFrontendLogs: true,
        startTimeout: 90_000,
        statusPollTimeout: 5_000,
      },
    ],
  ],
  mochaOpts: { ui: 'bdd', timeout: 90_000 },
  onPrepare: async () => prepareDesktopArtifactDirectories(),
  onComplete: async () => sanitizeE2EArtifacts(),
  afterSession: async () => cleanupDesktopE2EAfterSession(),
  afterTest: async function (test, _context, { passed }) {
    if (passed) return;
    const fileName = test.title.replaceAll(/[^a-zA-Z0-9_-]+/g, '-').replaceAll(/^-|-$/g, '');
    await browser.saveScreenshot(resolve(desktopArtifactRoot, 'screenshots', `${fileName || 'failure'}.png`));
  },
};
