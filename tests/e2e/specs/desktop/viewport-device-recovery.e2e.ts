import { expect } from '@wdio/globals';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';

describe('Infinite Viewer native device recovery', () => {
  it('recreates the renderer without terminating the desktop process', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await activateDesktopE2EApp();

    await browser.tauri.execute(
      async ({ core }, { presentOnMac }) => {
        const window = { label: 'main' };
        await core.invoke('plugin:app|app_show');
        await core.invoke('plugin:window|unminimize', window);
        await core.invoke('plugin:window|show', window);
        if (presentOnMac) await core.invoke('viewport_e2e_present');
        await core.invoke('plugin:window|set_focus', window);
      },
      { presentOnMac: process.platform === 'darwin' },
    );
    const payload = await browser.execute(() => {
      const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
      const app = document.querySelector<HTMLElement>('[data-testid="atlas-app"]');
      if (!viewport || !app) throw new TypeError('Native viewport geometry is unavailable');
      const rect = viewport.getBoundingClientRect();
      const theme = app.dataset['theme'];
      if (theme !== 'light' && theme !== 'dark') throw new TypeError('Application theme is unavailable');
      return {
        windowWidth: Math.max(window.innerWidth, 1),
        windowHeight: Math.max(window.innerHeight, 1),
        viewport: { x: rect.x, y: rect.y, width: Math.max(rect.width, 1), height: Math.max(rect.height, 1) },
        dpiScale: Math.max(window.devicePixelRatio, 0.25),
        layoutMode: 'grid',
        theme,
        instanceCount: 1,
      } as const;
    });
    await browser.tauri.execute(
      async ({ core }, viewportPayload) => core.invoke('viewport_sync', { payload: viewportPayload }),
      payload,
    );

    let initialSnapshot: unknown = null;
    let initialProbeError: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          await activateDesktopE2EApp();
          initialSnapshot = await browser.tauri.execute(
            async ({ core }, { presentOnMac }) => {
              if (presentOnMac) await core.invoke('viewport_e2e_present');
              return core.invoke('viewport_e2e_surface_snapshot');
            },
            { presentOnMac: process.platform === 'darwin' },
          );
          initialProbeError = null;
          return Number(Reflect.get(initialSnapshot ?? {}, 'frameIndex')) > 0;
        },
        { timeout: 15_000, interval: 100, timeoutMsg: 'Initial native viewport was not presented' },
      );
    } catch (error: unknown) {
      initialProbeError = error instanceof Error ? error.message : String(error);
      throw new Error(
        `Initial native viewport probe: ${JSON.stringify({ error: initialProbeError, snapshot: initialSnapshot })}`,
        { cause: error },
      );
    }

    const initialGeneration = Number(Reflect.get(initialSnapshot ?? {}, 'rendererGeneration'));
    const processId = Number(
      await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')),
    );
    await browser.tauri.execute(async ({ core }, { command }) => core.invoke(command), {
      command: process.platform === 'win32' ? 'viewport_e2e_destroy_device' : 'viewport_e2e_mark_device_lost',
    });
    await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_emit_resume'));
    await browser.pause(1_000);

    let recoverySnapshot: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          await activateDesktopE2EApp();
          recoverySnapshot = await browser.tauri.execute(
            async ({ core }, { presentOnMac }) => {
              if (presentOnMac) await core.invoke('viewport_e2e_present');
              return core.invoke('viewport_e2e_surface_snapshot');
            },
            { presentOnMac: process.platform === 'darwin' },
          );
          return (
            Number(Reflect.get(recoverySnapshot ?? {}, 'rendererGeneration')) === initialGeneration + 1 &&
            Reflect.get(recoverySnapshot ?? {}, 'deviceLost') === false &&
            Number(Reflect.get(recoverySnapshot ?? {}, 'frameIndex')) > 0
          );
        },
        {
          timeout: 15_000,
          interval: 100,
          timeoutMsg: `Native viewport did not recover: ${JSON.stringify(recoverySnapshot)}`,
        },
      );
    } catch (error: unknown) {
      let processAlive = true;
      try {
        process.kill(processId, 0);
      } catch {
        processAlive = false;
      }
      throw new Error(
        `Renderer recovery process ${processId} alive=${String(processAlive)}; last probe: ${JSON.stringify(recoverySnapshot)}`,
        { cause: error },
      );
    }

    expect(Reflect.get(recoverySnapshot ?? {}, 'rendererGeneration')).toBe(initialGeneration + 1);
  });
});
