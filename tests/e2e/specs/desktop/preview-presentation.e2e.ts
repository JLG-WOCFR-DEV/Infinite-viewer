import { expect } from '@wdio/globals';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import { showBalancedChrome } from '../../viewer-ui-support';

// GPU residency is a pipeline regression check. Native window capture must independently
// verify visible composition; these probes cannot prove the pixels reach the screen.
describe('native preview residency and refinement', () => {
  it('uploads the active sample after opening it through the user interface', async function () {
    this.timeout(60_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await activateDesktopE2EApp();
    await showBalancedChrome();
    await $('[data-testid="atlas-empty-open-samples"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('01-horizon.png');
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');

    let probe: unknown = null;
    let firstPreview: unknown = null;
    try {
      await browser.waitUntil(
        async () => {
          probe = await browser.tauri.execute(async ({ core }) => ({
            displayed: await core.invoke('viewport_displayed_preview'),
            surface: await core.invoke('viewport_e2e_surface_snapshot'),
            worker: await core.invoke('media_worker_status'),
          }));
          const displayed = Reflect.get(probe ?? {}, 'displayed') ?? {};
          return (
            Reflect.get(displayed, 'label') === '01-horizon.png' &&
            Number(Reflect.get(displayed, 'residentWidth')) > 0 &&
            Number(Reflect.get(displayed, 'residentHeight')) > 0
          );
        },
        {
          timeout: 20_000,
          interval: 250,
          timeoutMsg: 'Active Photo remained a placeholder without a resident GPU preview',
        },
      );
      firstPreview = probe;
      await browser.waitUntil(
        async () => {
          const displayed = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_displayed_preview'),
          );
          probe = displayed;
          return (
            Reflect.get(displayed ?? {}, 'label') === '01-horizon.png' &&
            Number(Reflect.get(displayed ?? {}, 'residentWidth')) === 512 &&
            Number(Reflect.get(displayed ?? {}, 'residentHeight')) === 384
          );
        },
        {
          timeout: 20_000,
          interval: 250,
          timeoutMsg: 'Active sample did not refine to its full 512 x 384 source resolution',
        },
      );
    } catch (error: unknown) {
      await $('[data-testid="diagnostic-console-toggle"]').click();
      const report = await $('[data-testid="diagnostic-console-report"]').getText();
      throw new Error(`Preview presentation probe: ${JSON.stringify(probe)}\n${report}`, { cause: error });
    }
    await writeFile(
      join(desktopArtifactRoot, 'preview-presentation.json'),
      JSON.stringify({ firstPreview, fullDetail: probe }, null, 2),
    );
  });
});
