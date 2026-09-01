import { execFile } from 'node:child_process';
import { mkdir } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const e2eRoot = dirname(fileURLToPath(import.meta.url));
const repositoryRoot = resolve(e2eRoot, '../..');
const execFileAsync = promisify(execFile);

export const desktopArtifactRoot = resolve(e2eRoot, 'artifacts/desktop');

export function resolveDesktopBinaryPath(configuredBinary: string): string {
  return resolve(repositoryRoot, configuredBinary);
}

export function desktopDriverPort(value = process.env['INFINITE_VIEWER_E2E_DRIVER_PORT']): number {
  if (value === undefined || value === '') {
    throw new Error('INFINITE_VIEWER_E2E_DRIVER_PORT must be provided by the desktop E2E launcher.');
  }
  const port = Number(value);
  if (!Number.isInteger(port) || port < 1 || port > 65_535) {
    throw new Error(
      `INFINITE_VIEWER_E2E_DRIVER_PORT must be an integer between 1 and 65535; received ${value}`,
    );
  }
  return port;
}

export async function prepareDesktopArtifactDirectories(artifactRoot = desktopArtifactRoot): Promise<void> {
  await Promise.all(
    ['logs', 'screenshots'].map((directory) => mkdir(resolve(artifactRoot, directory), { recursive: true })),
  );
}

export async function sanitizeE2EArtifacts(): Promise<void> {
  await execFileAsync(process.execPath, [resolve(repositoryRoot, 'scripts/sanitize-text-artifacts.mjs')], {
    cwd: repositoryRoot,
  });
}

export async function requestDesktopE2EExit(): Promise<void> {
  if (process.platform !== 'darwin') return;
  try {
    await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_request_exit'));
  } catch (error: unknown) {
    console.warn(`Unable to request native E2E cleanup: ${String(error)}`);
  }
}

export async function activateDesktopE2EApp(): Promise<void> {
  if (process.platform !== 'darwin') return;
  const bundlePath = process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'];
  if (!bundlePath) throw new Error('INFINITE_VIEWER_E2E_APP_BUNDLE is required for macOS surface tests.');
  await execFileAsync('/usr/bin/open', [bundlePath], { cwd: repositoryRoot });
}
