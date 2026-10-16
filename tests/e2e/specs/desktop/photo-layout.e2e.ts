import { expect } from '@wdio/globals';
import { join } from 'node:path';

import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import {
  expectDisabledPhotoNavigationDismissesTooltip,
  expectPhotoLayout,
  expectSlideshowPresentation,
  expectStableFilmstripSelection,
} from '../../photo-layout-support';
import { chooseViewerOption, showBalancedChrome } from '../../viewer-ui-support';

describe('native Photo spacing', () => {
  it('reserves space for the status and neighbours, and restores panels after presentation', async function () {
    this.timeout(120_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await activateDesktopE2EApp();
    await showBalancedChrome();
    await $('[data-testid="atlas-empty-open-samples"]').click();
    await expect($('[data-testid="inspector-name"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-context-status"]')).toBeDisplayed();
    await $('[data-testid="layout-focus"]').click();
    await expectPhotoLayout();
    await expectStableFilmstripSelection();
    for (let attempt = 0; attempt < 12; attempt += 1) {
      // Repeated native key input must fail immediately if the WebView loses focus.
      // oxlint-disable-next-line eslint/no-await-in-loop -- Each interaction must run in the same native session.
      await expectDisabledPhotoNavigationDismissesTooltip(true, activateDesktopE2EApp);
      // oxlint-disable-next-line eslint/no-await-in-loop -- Re-enter Photo before exercising its navigation.
      await $('[data-testid="layout-focus"]').click();
    }
    await browser.waitUntil(
      async () => {
        const stage = await browser.execute(() => {
          const rect = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
          return {
            x: rect?.x ?? 0,
            y: rect?.y ?? 0,
            width: rect?.width ?? 0,
            height: rect?.height ?? 0,
            dpi: window.devicePixelRatio,
            windowHeight: window.innerHeight,
          };
        });
        const surface = await browser.tauri.execute(async ({ core }) =>
          core.invoke('viewport_e2e_surface_snapshot'),
        );
        if (!surface || typeof surface !== 'object') return false;
        const surfaceHeight = Number(Reflect.get(surface, 'surfaceHeight'));
        const nativeHeight = Number(Reflect.get(surface, 'actualOverlayHeight'));
        const titlebarInset =
          process.platform === 'darwin' ? nativeHeight - stage.windowHeight * stage.dpi : 0;
        return (
          // Metal owns the whole macOS window; the overlay rect is the actual
          // image viewport within it, and must match the stage in both axes.
          Math.abs(Number(Reflect.get(surface, 'overlayX')) - stage.x * stage.dpi) <= 1 &&
          Math.abs(Number(Reflect.get(surface, 'overlayY')) - stage.y * stage.dpi - titlebarInset) <= 1 &&
          Math.abs(Number(Reflect.get(surface, 'overlayWidth')) - stage.width * stage.dpi) <= 1 &&
          Math.abs(Number(Reflect.get(surface, 'overlayHeight')) - stage.height * stage.dpi) <= 1 &&
          surfaceHeight === nativeHeight
        );
      },
      { timeoutMsg: 'The native image viewport must exclude the Photo footer' },
    );
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'photo-spacing-dark.png'));
    await chooseViewerOption('theme-toggle');
    await expectPhotoLayout();
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'photo-spacing-light.png'));
    await expectSlideshowPresentation(async () => {
      await browser.tauri.execute(async ({ core }) => core.invoke('viewport_e2e_present'));
      await browser.waitUntil(() => browser.execute(() => document.hasFocus()), {
        timeoutMsg: 'The native window must own keyboard focus before checking presentation shortcuts',
      });
    });
    await $('[data-testid="photo-filmstrip-item"]').click();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await $('[data-testid="photo-return"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
  });
});
