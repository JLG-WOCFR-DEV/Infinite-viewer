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
if (!configuredBinary) throw new Error('INFINITE_VIEWER_E2E_BINARY is required for the workstation soak.');
const appBinaryPath = resolveDesktopBinaryPath(configuredBinary);
if (!existsSync(appBinaryPath)) throw new Error(`Infinite Viewer binary does not exist: ${appBinaryPath}`);
if (!appBinaryPath.replaceAll('\\', '/').includes('/target/release/')) {
  throw new Error('The workstation soak requires the optimized target/release E2E binary.');
}
const configuredMachine = process.env['INFINITE_VIEWER_BENCH_MACHINE'] ?? process.env['ATLAS_BENCH_MACHINE'];
if (!configuredMachine?.trim()) {
  throw new Error('INFINITE_VIEWER_BENCH_MACHINE must identify the controlled workstation.');
}
const configuredOutput =
  process.env['INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT'] ?? process.env['ATLAS_WORKSTATION_BENCH_OUTPUT'];
if (!configuredOutput?.trim()) {
  throw new Error('INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT must name the local benchmark JSON.');
}

export const config: WdioTauriConfig = {
  runner: 'local',
  specs:
    process.platform === 'win32'
      ? [
          './specs/workstation/native-os-input.workstation.e2e.ts',
          './specs/workstation/native-pan-zoom.workstation.e2e.ts',
        ]
      : ['./specs/workstation/native-pan-zoom.workstation.e2e.ts'],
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
    ['junit', { outputDir: desktopArtifactRoot, outputFileFormat: () => 'workstation-junit.xml' }],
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
  mochaOpts: { ui: 'bdd', timeout: 180_000 },
  onPrepare: async () => prepareDesktopArtifactDirectories(),
  onComplete: async () => sanitizeE2EArtifacts(),
  afterSession: async () => cleanupDesktopE2EAfterSession(),
};
