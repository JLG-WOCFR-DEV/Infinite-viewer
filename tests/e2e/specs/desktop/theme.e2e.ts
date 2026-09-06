import { expect } from '@wdio/globals';
import { join } from 'node:path';

import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import { chooseViewerOption } from '../../viewer-ui-support';

async function expectUncoveredNativeViewport(): Promise<void> {
  // Windows/Linux use native overlays above the WebView; Metal sits below it on macOS.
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

async function captureGallery(theme: 'dark' | 'light'): Promise<void> {
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', theme);
  await browser.waitUntil(
    async () => {
      const state = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_benchmark_snapshot'),
      );
      return (
        Number(Reflect.get(state ?? {}, 'instanceCount')) === 3 &&
        Number(Reflect.get(state ?? {}, 'frameIndex')) > 0
      );
    },
    { timeout: 15_000, timeoutMsg: 'The native sample gallery did not render' },
  );
  await expectUncoveredNativeViewport();
  await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', `u1-${theme}-gallery.png`));
}

describe('macOS theme in the native WebView', () => {
  it('opens bundled images through the normal UI and keeps display options usable in both themes', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await activateDesktopE2EApp();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="theme-style-macos"]').click();
    await $('[data-testid="theme-dark"]').click();
    await $('[data-testid="font-family-system"]').click();
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-minimal"]').click();
    await $('[data-testid="preferences-done"]').click();
    await $('[data-testid="command-palette-trigger"]').click();
    await $('[data-testid="command-palette-input"]').setValue('exemple');
    await $('[data-testid="command-open-samples"]').click();
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
    await browser.waitUntil(
      async () =>
        (await browser.execute(
          () => document.querySelectorAll('[data-testid="atlas-viewport"] [role="option"]').length,
        )) === 3,
    );
    await chooseViewerOption('camera-reset');
    await captureGallery('dark');
    await chooseViewerOption('theme-toggle');
    await captureGallery('light');
    await chooseViewerOption('interface-mode-toggle');
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-interface-mode', 'spatial');
    await expectUncoveredNativeViewport();
    await chooseViewerOption('interface-mode-toggle');
    await $('[data-testid="viewer-options-trigger"]').click();
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'u1-light-gallery-menu.png'));
  });
});
