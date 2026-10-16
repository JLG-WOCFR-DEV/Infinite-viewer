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
import PerSpecJunitReporter from './junit-per-spec-reporter';
import { desktopSpecPatterns, desktopSpecExclusions } from './scripts/desktop-specs.mjs';

const configuredBinary = process.env['INFINITE_VIEWER_E2E_BINARY'] ?? process.env['ATLAS_E2E_BINARY'];
if (!configuredBinary) {
  throw new Error(
    'INFINITE_VIEWER_E2E_BINARY must point to an Infinite Viewer binary built with Cargo feature `e2e`.',
  );
}
const appBinaryPath = resolveDesktopBinaryPath(configuredBinary);
if (!existsSync(appBinaryPath)) {
  throw new Error(`Infinite Viewer E2E binary does not exist: ${appBinaryPath}`);
}
const repositoryRoot = resolve(import.meta.dirname, '../..');
const macosBundlePath = resolve(repositoryRoot, 'target/debug/e2e-bundle/Infinite Viewer E2E.app');
const macosLauncherPath = resolve(import.meta.dirname, 'scripts/launch-macos-e2e-app.mjs');
const canonicalWorkerPath = resolve(
  process.platform === 'darwin' ? macosBundlePath : appBinaryPath,
  process.platform === 'darwin' ? 'Contents/MacOS' : '..',
  process.platform === 'win32' ? 'infinite-viewer-media-worker.exe' : 'infinite-viewer-media-worker',
);
const launchBinaryPath = process.platform === 'darwin' ? process.execPath : appBinaryPath;

export const config: WdioTauriConfig = {
  runner: 'local',
  specs: process.env['INFINITE_VIEWER_E2E_SPEC']
    ? [process.env['INFINITE_VIEWER_E2E_SPEC']]
    : desktopSpecPatterns,
  // Explicit manual scenarios are opt-in; restart scenarios use the two-process launcher.
  exclude: process.env['INFINITE_VIEWER_E2E_SPEC'] ? [] : desktopSpecExclusions,
  maxInstances: 1,
  capabilities: [
    {
      browserName: 'tauri',
      'tauri:options': { application: launchBinaryPath },
    },
  ],
  logLevel: 'info',
  outputDir: resolve(desktopArtifactRoot, 'logs'),
  waitforTimeout: 15_000,
  connectionRetryTimeout: 45_000,
  connectionRetryCount: 1,
  framework: 'mocha',
  reporters: ['spec', [PerSpecJunitReporter, { outputDir: desktopArtifactRoot }]],
  services: [
    [
      '@wdio/tauri-service',
      {
        appBinaryPath: launchBinaryPath,
        ...(process.platform === 'darwin'
          ? {
              appArgs: [macosLauncherPath],
              env: {
                INFINITE_VIEWER_E2E_APP_BUNDLE: macosBundlePath,
                INFINITE_VIEWER_MEDIA_WORKER_PATH: canonicalWorkerPath,
              },
            }
          : process.platform === 'linux'
            ? {
                env: {
                  GDK_BACKEND: 'x11',
                  GDK_SCALE: '1',
                  INFINITE_VIEWER_MEDIA_WORKER_PATH: canonicalWorkerPath,
                  WEBKIT_DISABLE_DMABUF_RENDERER: '1',
                },
              }
            : {}),
        driverProvider: 'embedded',
        embeddedPort: desktopDriverPort(),
        captureBackendLogs: true,
        captureFrontendLogs: true,
        startTimeout: 90_000,
        statusPollTimeout: 5_000,
      },
    ],
  ],
  mochaOpts: { ui: 'bdd', timeout: 60_000 },
  onPrepare: async () => prepareDesktopArtifactDirectories(),
  onComplete: async () => sanitizeE2EArtifacts(),
  afterSession: async () => cleanupDesktopE2EAfterSession(),
  afterTest: async function (test, _context, { passed }) {
    if (passed) return;
    const fileName = test.title.replaceAll(/[^a-zA-Z0-9_-]+/g, '-').replaceAll(/^-|-$/g, '');
    await browser.saveScreenshot(resolve(desktopArtifactRoot, 'screenshots', `${fileName || 'failure'}.png`));
  },
};
