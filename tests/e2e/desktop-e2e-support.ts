import { execFile } from 'node:child_process';
import { mkdir } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

import { stopMacosE2eAppProcesses } from './scripts/macos-e2e-app.mjs';
import { assertDesktopSessionAvailable, readDesktopSessionState } from './scripts/desktop-session.mjs';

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
  await execFileAsync(
    process.execPath,
    [resolve(repositoryRoot, 'scripts/sanitize-text-artifacts.mjs'), '--e2e-only'],
    { cwd: repositoryRoot },
  );
}

export async function requestDesktopE2EExit(): Promise<void> {
  if (process.platform !== 'darwin') return;
  try {
    await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_request_exit'));
  } catch (error: unknown) {
    console.warn(`Unable to request native E2E cleanup: ${String(error)}`);
  }
}

/** Keep the embedded driver alive until WebDriver has deleted its session. */
export async function cleanupDesktopE2EAfterSession(platform = process.platform): Promise<void> {
  if (platform !== 'darwin') return;
  await stopMacosE2eAppProcesses(repositoryRoot);
}

export async function activateDesktopE2EApp(): Promise<void> {
  if (process.platform !== 'darwin') return;
  await assertDesktopSessionAvailable();
  const bundlePath = process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'];
  if (!bundlePath) throw new Error('INFINITE_VIEWER_E2E_APP_BUNDLE is required for macOS surface tests.');
  await execFileAsync('/usr/bin/open', [bundlePath], { cwd: repositoryRoot });
  // LaunchServices returns before AppKit/WKWebView have acquired keyboard focus.
  // A DOM focus() call can succeed while native key events still go to another app.
  await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_present'));
  await waitForDesktopE2EKeyboardFocus();
}

export async function waitForDesktopE2EKeyboardFocus(): Promise<void> {
  try {
    await browser.waitUntil(() => browser.execute(() => document.hasFocus()), {
      timeout: 5_000,
      interval: 50,
      timeoutMsg: 'The native E2E WebView did not acquire keyboard focus',
    });
  } catch (error: unknown) {
    // Observe the failed state without activating the app again and erasing the evidence.
    const [nativeState, documentState, sessionState] = await Promise.allSettled([
      browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_window_state')),
      browser.execute(() => ({
        focused: document.hasFocus(),
        visibility: document.visibilityState,
        readyState: document.readyState,
        activeTag: document.activeElement?.tagName ?? null,
      })),
      readDesktopSessionState(),
    ]);
    const state = {
      native: nativeState.status === 'fulfilled' ? nativeState.value : 'unavailable',
      document: documentState.status === 'fulfilled' ? documentState.value : 'unavailable',
      session: sessionState.status === 'fulfilled' ? sessionState.value : 'unavailable',
    };
    throw new Error(`The native E2E WebView did not acquire keyboard focus; state=${JSON.stringify(state)}`, {
      cause: error,
    });
  }
}
