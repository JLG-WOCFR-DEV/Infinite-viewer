import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';
import {
  expectDisabledPhotoNavigationDismissesTooltip,
  expectPhotoLayout,
  expectSlideshowPresentation,
  expectStableFilmstripSelection,
} from '../../photo-layout-support';
import { chooseViewerOption, showBalancedChrome } from '../../viewer-ui-support';

describe('Photo spacing and presentation', () => {
  beforeEach(async () => {
    await browser.url('/');
    await browser.execute(() => {
      localStorage.removeItem('infinite-viewer.ui-preferences.v1');
      localStorage.removeItem('infinite-viewer.interface-mode');
    });
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const hydrate = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'hydrateLibrary') : null;
      if (typeof hydrate !== 'function') throw new Error('Library bridge missing');
      const rootId = '89000000-0000-4000-8000-000000000001';
      Reflect.apply(hydrate, bridge, [
        {
          rootId,
          rootPath: '/synthetic/zeiger-photo',
          total: 3,
          scanSummary: {
            discoveredCount: 3,
            skippedCount: 0,
            removedLocationCount: 0,
            recoveredFromScanId: null,
          },
          offset: 0,
          assets: Array.from({ length: 3 }, (_, index) => ({
            rootId,
            assetId: `89000000-0000-4000-8000-00000000001${index}`,
            locationKey: `89000000-0000-4000-8000-00000000002${index}`,
            layoutIndex: index,
            relativePath: `photo-${index}.png`,
            fileName: `photo-${index}.png`,
            mediaType: 'image/png',
            width: 2000,
            height: 1200,
            rating: 0,
            favorite: false,
            label: null,
            missing: false,
            geometryRevision: 0,
            quarterTurns: 0,
            straightenDegrees: 0,
            crop: null,
            previewCachePath: null,
          })),
        },
      ]);
    });
    await showBalancedChrome();
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  });

  for (const [width, height] of [
    [1024, 700],
    [1440, 900],
  ] as const) {
    it(`keeps Photo controls and status separate at ${width} × ${height}`, async () => {
      await browser.setWindowSize(width, height);
      await expectPhotoLayout();
      await chooseViewerOption('theme-toggle');
      await expectPhotoLayout();
      await mkdir('./artifacts/browser/screenshots', { recursive: true });
      await browser.saveScreenshot(`./artifacts/browser/screenshots/photo-layout-${width}.png`);
      await chooseViewerOption('theme-toggle');
      await expect($('[data-testid="photo-return"]')).toBeDisplayed();
      await $('[data-testid="photo-return"]').click();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
    });
  }

  it('presents the slideshow without panels and restores the saved workspace on Escape', async () => {
    await expectSlideshowPresentation();
  });

  it('keeps filmstrip geometry stable and keyboard focus distinct from selection in both themes', async () => {
    await expectStableFilmstripSelection();
    await chooseViewerOption('theme-toggle');
    await expectStableFilmstripSelection();
  });

  it('keeps an empty note compact and expands it while editing', async () => {
    const note = $('[data-testid="inspector-note"]');
    await note.waitForEnabled();
    const compactHeight = (await note.getSize()).height;
    expect(compactHeight).toBeLessThanOrEqual(36);
    await note.click();
    expect((await note.getSize()).height).toBeGreaterThanOrEqual(80);
    await $('[data-testid="inspector-name"]').click();
    expect((await note.getSize()).height).toBe(compactHeight);
  });

  it('dismisses a navigation tooltip when its button becomes disabled and keeps Escape available', async () => {
    await expectDisabledPhotoNavigationDismissesTooltip();
  });

  it('keeps the active Photo when clicking its surrounding space and zooming twice', async () => {
    const surface = $('[data-testid="atlas-viewport"] [role="listbox"]');
    await surface.click();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await expect($('[data-testid="inspector-name"]')).toHaveText('photo-0.png');
    await surface.doubleClick();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-focus-inspect', 'actual');
    await surface.doubleClick();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-focus-inspect', 'fit');
    await expect($('[data-testid="inspector-name"]')).toHaveText('photo-0.png');
  });
});
