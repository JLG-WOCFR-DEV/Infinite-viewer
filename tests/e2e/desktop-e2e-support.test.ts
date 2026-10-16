import { access, mkdtemp, readFile, rm } from 'node:fs/promises';
import { execFile } from 'node:child_process';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  desktopDriverPort,
  prepareDesktopArtifactDirectories,
  resolveDesktopBinaryPath,
  cleanupDesktopE2EAfterSession,
  waitForDesktopE2EKeyboardFocus,
  activateDesktopE2EApp,
} from './desktop-e2e-support';
import { stopMacosE2eAppProcesses } from './scripts/macos-e2e-app.mjs';
import { assertDesktopSessionAvailable, readDesktopSessionState } from './scripts/desktop-session.mjs';

vi.mock('node:child_process', () => ({
  execFile: vi.fn<
    (file: string, args: string[], options: unknown, callback: (error: null, output: string) => void) => void
  >((_file, _args, _options, callback) => callback(null, '')),
}));

vi.mock('./scripts/desktop-session.mjs', () => ({
  assertDesktopSessionAvailable: vi.fn<typeof assertDesktopSessionAvailable>(),
  readDesktopSessionState: vi.fn<typeof readDesktopSessionState>(),
}));

const unlockedSession = { platform: 'darwin', screenLocked: false, probe: 'ok' } as const;

beforeEach(() => {
  vi.mocked(assertDesktopSessionAvailable).mockReset().mockResolvedValue(unlockedSession);
  vi.mocked(readDesktopSessionState).mockReset().mockResolvedValue(unlockedSession);
});

vi.mock('./scripts/macos-e2e-app.mjs', () => ({
  stopMacosE2eAppProcesses: vi.fn<typeof stopMacosE2eAppProcesses>().mockResolvedValue([]),
}));

const temporaryDirectories: Array<string> = [];

afterEach(async () => {
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  await Promise.all(
    temporaryDirectories.splice(0).map((directory) => rm(directory, { recursive: true, force: true })),
  );
});

describe('desktop E2E support', () => {
  it.runIf(process.platform === 'darwin')(
    'does not activate an application in a locked session',
    async () => {
      const failure = new Error('Native desktop E2E cannot run: macOS session is locked.');
      vi.mocked(assertDesktopSessionAvailable).mockRejectedValue(failure);
      vi.stubEnv('INFINITE_VIEWER_E2E_APP_BUNDLE', '/test-owned/Infinite Viewer E2E.app');
      const present = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
      const focus = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
      vi.stubGlobal('browser', { tauri: { execute: present }, waitUntil: focus });

      await expect(activateDesktopE2EApp()).rejects.toBe(failure);
      expect(execFile).not.toHaveBeenCalled();
      expect(present).not.toHaveBeenCalled();
      expect(focus).not.toHaveBeenCalled();
    },
  );

  it('records a session that locks during focus acquisition without replacing the original failure', async () => {
    const failure = new Error('focus was not acquired');
    const lockedSession = { platform: 'darwin', screenLocked: true, probe: 'ok' } as const;
    vi.mocked(readDesktopSessionState).mockResolvedValue(lockedSession);
    vi.stubGlobal('browser', {
      waitUntil: vi.fn<() => Promise<void>>().mockRejectedValue(failure),
      execute: vi.fn<() => Promise<null>>().mockResolvedValue(null),
      tauri: { execute: vi.fn<() => Promise<null>>().mockResolvedValue(null) },
    });

    await expect(waitForDesktopE2EKeyboardFocus()).rejects.toMatchObject({
      cause: failure,
      message: expect.stringContaining(`"session":${JSON.stringify(lockedSession)}`),
    });
    expect(assertDesktopSessionAvailable).not.toHaveBeenCalled();
    expect(execFile).not.toHaveBeenCalled();
  });

  it('keeps native and document state with the original keyboard-focus failure', async () => {
    const failure = new Error('The native E2E WebView did not acquire keyboard focus');
    const nativeState = { applicationActive: true, windowKey: true, windowMain: true };
    const documentState = {
      focused: false,
      visibility: 'visible',
      readyState: 'complete',
      activeTag: 'BODY',
    };
    vi.stubGlobal('browser', {
      waitUntil: vi.fn<() => Promise<void>>().mockRejectedValue(failure),
      execute: vi.fn<() => Promise<typeof documentState>>().mockResolvedValue(documentState),
      tauri: { execute: vi.fn<() => Promise<typeof nativeState>>().mockResolvedValue(nativeState) },
    });

    await expect(waitForDesktopE2EKeyboardFocus()).rejects.toMatchObject({
      cause: failure,
      message: expect.stringContaining(
        JSON.stringify({ native: nativeState, document: documentState, session: unlockedSession }),
      ),
    });
  });

  it('preserves the focus failure when a diagnostic probe is unavailable', async () => {
    const failure = new Error('The native E2E WebView did not acquire keyboard focus');
    const documentState = { focused: false, visibility: 'hidden', readyState: 'complete', activeTag: null };
    vi.stubGlobal('browser', {
      waitUntil: vi.fn<() => Promise<void>>().mockRejectedValue(failure),
      execute: vi.fn<() => Promise<typeof documentState>>().mockResolvedValue(documentState),
      tauri: { execute: vi.fn<() => Promise<never>>().mockRejectedValue(new Error('IPC unavailable')) },
    });

    await expect(waitForDesktopE2EKeyboardFocus()).rejects.toMatchObject({
      cause: failure,
      message: expect.stringContaining(
        JSON.stringify({ native: 'unavailable', document: documentState, session: unlockedSession }),
      ),
    });
  });

  it('does not issue native diagnostic commands after focus succeeds', async () => {
    const nativeProbe = vi.fn<() => Promise<unknown>>();
    vi.stubGlobal('browser', {
      waitUntil: vi.fn<() => Promise<void>>().mockResolvedValue(undefined),
      tauri: { execute: nativeProbe },
    });

    await expect(waitForDesktopE2EKeyboardFocus()).resolves.toBeUndefined();
    expect(nativeProbe).not.toHaveBeenCalled();
  });

  it('cleans up the exact macOS E2E application after the session has ended', async () => {
    await cleanupDesktopE2EAfterSession('darwin');
    expect(stopMacosE2eAppProcesses).toHaveBeenCalledExactlyOnceWith(resolve(import.meta.dirname, '../..'));
  });

  it('leaves other platforms to their native driver cleanup', async () => {
    await cleanupDesktopE2EAfterSession('win32');
    await cleanupDesktopE2EAfterSession('linux');
    expect(stopMacosE2eAppProcesses).not.toHaveBeenCalled();
  });

  it('resolves workflow binary paths from the repository root', () => {
    expect(resolveDesktopBinaryPath('target/debug/infinite-viewer')).toBe(
      resolve(import.meta.dirname, '../..', 'target/debug/infinite-viewer'),
    );
  });

  it('requires a valid launcher-owned WebDriver port', () => {
    expect(desktopDriverPort('49152')).toBe(49_152);
    expect(() => desktopDriverPort(undefined)).toThrow(/must be provided/u);
    expect(() => desktopDriverPort('4445.5')).toThrow(/integer between 1 and 65535/u);
    expect(() => desktopDriverPort('70000')).toThrow(/integer between 1 and 65535/u);
  });

  it('creates log and screenshot directories before WebDriver starts', async () => {
    const artifactRoot = await mkdtemp(resolve(tmpdir(), 'infinite-viewer-e2e-'));
    temporaryDirectories.push(artifactRoot);

    await prepareDesktopArtifactDirectories(artifactRoot);

    await Promise.all(
      ['logs', 'screenshots'].map((directory) =>
        expect(access(resolve(artifactRoot, directory))).resolves.toBeUndefined(),
      ),
    );
  });

  it('builds canonical and compatibility media workers before the native test shell', async () => {
    const packageJson: unknown = JSON.parse(
      await readFile(resolve(import.meta.dirname, '../..', 'package.json'), 'utf8'),
    );
    const scripts =
      typeof packageJson === 'object' && packageJson !== null ? Reflect.get(packageJson, 'scripts') : null;
    const buildCommand =
      typeof scripts === 'object' && scripts !== null ? Reflect.get(scripts, 'build:e2e:desktop') : null;

    expect(typeof buildCommand).toBe('string');
    expect(buildCommand).toContain('cargo build --locked -p infinite-viewer-media-worker');
    expect(buildCommand).toContain('--bin infinite-viewer-media-worker');
    expect(buildCommand).toContain('--bin atlas-media-worker');
    expect(buildCommand).toContain('tauri build');
  });

  it('launches macOS viewport tests through a foreground application bundle', async () => {
    const repositoryRoot = resolve(import.meta.dirname, '../..');
    const [configSource, runnerSource, launcherSource] = await Promise.all([
      readFile(resolve(import.meta.dirname, 'wdio.desktop.conf.ts'), 'utf8'),
      readFile(resolve(import.meta.dirname, 'scripts/run-desktop-e2e.mjs'), 'utf8'),
      readFile(resolve(import.meta.dirname, 'scripts/launch-macos-e2e-app.mjs'), 'utf8'),
    ]);
    const bundleSource = await readFile(resolve(import.meta.dirname, 'scripts/macos-e2e-app.mjs'), 'utf8');

    expect(configSource).toContain('launch-macos-e2e-app.mjs');
    expect(configSource).toContain('INFINITE_VIEWER_E2E_APP_BUNDLE');
    expect(configSource).toContain('WEBKIT_DISABLE_DMABUF_RENDERER');
    expect(configSource).toContain("GDK_BACKEND: 'x11'");
    expect(configSource).toContain("GDK_SCALE: '1'");
    const overlaySource = await readFile(
      resolve(import.meta.dirname, 'specs/desktop/viewport-overlay.e2e.ts'),
      'utf8',
    );
    expect(overlaySource).toContain("process.platform === 'win32' || process.platform === 'linux'");
    expect(configSource).toContain('embeddedPort: desktopDriverPort()');
    expect(runnerSource).toContain('prepareMacosE2eApp');
    expect(runnerSource).toContain('stopMacosE2eAppProcesses');
    expect(runnerSource).toContain('desktopDriverEnvironment(driverPort)');
    expect(launcherSource).toContain("spawn('/usr/bin/open'");
    expect(launcherSource).toContain("'-W', '-n', '-F'");
    expect(launcherSource).toContain('INFINITE_VIEWER_MEDIA_WORKER_PATH');
    expect(bundleSource).toContain("'/usr/bin/codesign'");
    expect(repositoryRoot).toBe(resolve(import.meta.dirname, '../..'));
  });

  it('keeps native E2E app data isolated from the regular desktop profile', async () => {
    const repositoryRoot = resolve(import.meta.dirname, '../..');
    const regularConfig: unknown = JSON.parse(
      await readFile(resolve(repositoryRoot, 'apps/desktop/src-tauri/tauri.conf.json'), 'utf8'),
    );
    const e2eConfig: unknown = JSON.parse(
      await readFile(resolve(repositoryRoot, 'tests/e2e/tauri.e2e.conf.json'), 'utf8'),
    );
    const regularIdentifier =
      typeof regularConfig === 'object' && regularConfig !== null
        ? Reflect.get(regularConfig, 'identifier')
        : null;
    const e2eIdentifier =
      typeof e2eConfig === 'object' && e2eConfig !== null ? Reflect.get(e2eConfig, 'identifier') : null;

    expect(typeof e2eIdentifier).toBe('string');
    expect(e2eIdentifier).not.toBe(regularIdentifier);
    expect(e2eIdentifier).toMatch(/\.e2e$/);
    const e2eCapabilities =
      typeof e2eConfig === 'object' && e2eConfig !== null
        ? Reflect.get(Reflect.get(Reflect.get(e2eConfig, 'app') ?? {}, 'security') ?? {}, 'capabilities')
        : null;
    const wdioCapability = Array.isArray(e2eCapabilities)
      ? e2eCapabilities.find(
          (capability) =>
            typeof capability === 'object' &&
            capability !== null &&
            Reflect.get(capability, 'identifier') === 'infinite-viewer-e2e-wdio',
        )
      : null;
    const wdioPermissions = Reflect.get(wdioCapability ?? {}, 'permissions');
    expect(wdioPermissions).toEqual(
      expect.arrayContaining([
        'core:app:allow-app-show',
        'core:window:allow-is-always-on-top',
        'core:window:allow-hide',
        'core:window:allow-set-always-on-top',
        'core:window:allow-set-focus',
        'core:window:allow-show',
        'core:window:allow-unminimize',
      ]),
    );
  });
});
