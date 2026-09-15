import { expect } from '@wdio/globals';
import { join } from 'node:path';

import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import { chooseViewerOption, showBalancedChrome } from '../../viewer-ui-support';

async function expectUncoveredNativeViewport(): Promise<void> {
  if (process.platform !== 'darwin') return;
  const opaqueLayers = await browser.execute(() => {
    const layers: Array<{ element: string; background: string }> = [];
    let element = document.querySelector('[data-testid="atlas-viewport"]');
    if (!element) throw new Error('Native viewport is missing');
    while (element) {
      const background = getComputedStyle(element).backgroundColor;
      if (background !== 'transparent' && background !== 'rgba(0, 0, 0, 0)') {
        layers.push({ element: element.getAttribute('data-testid') ?? element.tagName, background });
      }
      element = element.parentElement;
    }
    return layers;
  });
  expect(opaqueLayers).toEqual([]);
}

async function focusViewport(): Promise<void> {
  await browser.execute(() => {
    const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
    listbox.focus();
  });
}

async function enterPhoto(): Promise<void> {
  await focusViewport();
  await browser.keys('Space');
  const app = $('[data-testid="atlas-app"]');
  await expect(app).toHaveAttribute('data-layout-mode', 'focus');
  await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
}

async function leavePhoto(): Promise<void> {
  await focusViewport();
  await browser.keys('Escape');
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
}

async function waitForNativePhotoFrame(): Promise<void> {
  let probe: unknown = null;
  try {
    await browser.waitUntil(
      async () => {
        await activateDesktopE2EApp();
        probe = await browser.tauri.execute(async ({ core }) => ({
          benchmark: await core.invoke('viewport_benchmark_snapshot'),
          surface: await core.invoke('viewport_e2e_surface_snapshot'),
          worker: await core.invoke('media_worker_status'),
        }));
        const instanceCount = Number(
          Reflect.get(Reflect.get(probe ?? {}, 'benchmark') ?? {}, 'instanceCount'),
        );
        const frameIndex = Number(Reflect.get(Reflect.get(probe ?? {}, 'benchmark') ?? {}, 'frameIndex'));
        const frameTarget = Reflect.get(Reflect.get(probe ?? {}, 'surface') ?? {}, 'frameTarget');
        const health = Reflect.get(Reflect.get(probe ?? {}, 'worker') ?? {}, 'health');
        return (
          instanceCount === 1 &&
          frameIndex > 0 &&
          (frameTarget === 'surface' || frameTarget === 'offscreenE2e') &&
          (health === 'ready' || health === 'busy')
        );
      },
      { timeout: 45_000, interval: 250, timeoutMsg: 'Native Photo frame did not present' },
    );
  } catch (error: unknown) {
    throw new Error(`Native Photo probe: ${JSON.stringify(probe)}`, { cause: error });
  }
}

describe('native Photo quality', () => {
  it('renders Photo on Metal, keeps wrap off by default, then loops after the preference', async function () {
    this.timeout(180_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await activateDesktopE2EApp();
    await showBalancedChrome();
    const samples = $('[data-testid="atlas-empty-open-samples"]');
    if (await samples.isExisting()) await samples.click();
    await expect($('[data-testid="inspector-name"]')).toBeDisplayed();

    await enterPhoto();
    await waitForNativePhotoFrame();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await expect($('[data-testid="focus-navigate-previous"]')).toBeDisabled();
    await expect($('[data-testid="focus-navigate-next"]')).toBeEnabled();
    await $('[data-testid="diagnostic-console-toggle"]').click();
    const preview = $('[data-testid="diagnostic-displayed-preview"]');
    await expect(preview).toBeDisplayed();
    await expect(preview).toHaveText(expect.stringContaining('Affichage'));
    await expect(preview).not.toHaveText(expect.stringContaining('LOD 4096'));
    await $('[data-testid="diagnostic-console-close"]').click();
    await $('[data-testid="focus-navigate-next"]').click();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 3');
    await $('[data-testid="focus-navigate-previous"]').click();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await expectUncoveredNativeViewport();
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'g7-photo-dark.png'));
    await chooseViewerOption('theme-toggle');
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'light');
    await expectUncoveredNativeViewport();
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'g7-photo-light.png'));

    await leavePhoto();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    const wrap = $('[data-testid="pref-wrap-folder"]');
    if ((await wrap.getAttribute('aria-checked')) !== 'true') await wrap.click();
    await expect(wrap).toHaveAttribute('aria-checked', 'true');
    await $('[data-testid="preferences-done"]').click();
    await enterPhoto();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await expect($('[data-testid="focus-navigate-previous"]')).toBeEnabled();
    await $('[data-testid="focus-navigate-previous"]').click();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('3 / 3');
  });
});
