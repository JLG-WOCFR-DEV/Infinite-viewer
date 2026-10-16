import { expect } from '@wdio/globals';
import { Key } from 'webdriverio';
import { mkdir } from 'node:fs/promises';

import { pressPrimaryKey } from '../../viewer-ui-support';

async function focusPhoto(): Promise<void> {
  await browser.execute(() => {
    const viewport = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(viewport instanceof HTMLElement)) throw new Error('Photo viewport missing');
    viewport.focus();
  });
}

describe('Photo commands inspired by Zeiger', () => {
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
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  });

  it('fills, keeps Fill on navigation, and restores image-only without changing preferences', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="focus-fill"]').click();
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await focusPhoto();
    await browser.keys('ArrowRight');
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 3');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await browser.keys('h');
    await expect($('[data-testid="atlas-toolbar"]')).not.toBeDisplayed();
    await expect($('[data-testid="photo-filmstrip"]')).not.toExist();
    await browser.keys('Escape');
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await browser.keys('b');
    await expect(app).toHaveAttribute('data-photo-background', 'black');
    await browser.keys('t');
    await expect($('[data-testid="photo-filmstrip"]')).not.toExist();
    await browser.keys('t');
    await expect($('[data-testid="photo-filmstrip"]')).toBeDisplayed();
    // Numeric keypad input avoids ChromeDriver adding Shift for the local number-row layout.
    await pressPrimaryKey(Key.Numpad0);
    await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
  });

  it('applies the Zeiger profile, reveals hidden controls from keyboard focus and keeps editors in control', async () => {
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-shortcuts"]').waitForDisplayed();
    await $('[data-testid="preferences-tab-shortcuts"]').click();
    await $('[data-testid="shortcut-preset-zeiger"]').click();
    await expect($('[data-testid="shortcut-panDown"]')).toHaveText('S');
    await expect($('[data-testid="shortcut-binding-issues"]')).not.toExist();
    await $('[data-testid="preferences-done"]').click();
    await focusPhoto();
    await $('[data-testid="atlas-viewport"] [role="listbox"]').moveTo({ xOffset: 150, yOffset: 100 });
    await browser.waitUntil(
      async () => Number((await $('[data-testid="photo-controls"]').getCSSProperty('opacity')).value) === 0,
    );
    await browser.execute(() => {
      const button = document.querySelector('[data-testid="focus-navigate-next"]');
      if (!(button instanceof HTMLElement)) throw new Error('Next button missing');
      button.focus();
    });
    await browser.waitUntil(
      async () => Number((await $('[data-testid="photo-controls"]').getCSSProperty('opacity')).value) === 1,
    );
    await focusPhoto();
    await browser.keys('c');
    await expect($('[data-testid="atlas-inspector"]')).toBeDisplayed();
    await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
    await browser.keys('Escape');
    await browser.keys('F2');
    await expect($('[data-testid="rename-template"]')).toBeDisplayed();
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="rename-template"]').click();
    await pressPrimaryKey('a');
    await browser.keys(['Backspace', 'h', 'b', 't', 'q']);
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect(app).toHaveAttribute('data-photo-background', 'theme');
    await expect($('[data-testid="rename-template"]')).toHaveValue('hbtq');
  });

  it('finds an action, customizes its key and shows the current Photo help', async () => {
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-shortcuts"]').waitForDisplayed();
    await $('[data-testid="preferences-tab-shortcuts"]').click();
    await $('[data-testid="shortcut-search"]').setValue('remplir');
    await expect($('[data-testid="shortcut-fill"]')).toBeDisplayed();
    await expect($('[data-testid="shortcut-rename"]')).not.toExist();
    await $('[data-testid="shortcut-fill"]').click();
    await browser.keys(['Alt', 'p', 'NULL']);
    await expect($('[data-testid="shortcut-fill"]')).toHaveText(/P/u);
    await $('[data-testid="preferences-done"]').click();
    await focusPhoto();
    await browser.keys(['Alt', 'p', 'NULL']);
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-focus-inspect', 'fill');
    await $('[data-testid="focus-fit"]').moveTo();
    await $('[data-testid="focus-fill"]').moveTo();
    await $('[data-testid="icon-button-tooltip"]').waitForDisplayed();
    await expect($('[data-testid="icon-button-tooltip"]')).toHaveText(/Remplir.*P/u);
    await focusPhoto();
    // Chrome maps '?' to Shift+Slash, which yields M on the host AZERTY layout.
    // The native scenario and keyboard unit test cover '?'; use the visible command here.
    await $('[data-testid="command-palette-trigger"]').click();
    await $('[data-testid="command-palette-input"]').setValue('Aide des raccourcis');
    await $('[data-testid="command-shortcut-help"]').click();
    await expect($('[data-testid="shortcut-help"]')).toHaveText(/Raccourcis · Photo/u);
    await expect($('[data-testid="shortcut-help"]')).toHaveText(/Lecture \/ pause · image animée/u);
    await expect($('[data-testid="shortcut-help"]')).toHaveText(/Remplir/u);
    await expect($('[data-testid="shortcut-help"]')).not.toHaveText(/Annuler le canvas/u);
  });

  it('keeps pixel inspection in Photo and closes the pipette with Escape', async () => {
    await focusPhoto();
    await browser.keys('g');
    await expect($('[data-testid="focus-pixel-grid"]')).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="photo-pixel-grid-hint"]')).toBeDisplayed();
    await browser.keys('p');
    await expect($('[data-testid="focus-color-picker"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('Escape');
    await expect($('[data-testid="focus-color-picker"]')).toHaveAttribute('aria-pressed', 'false');
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  });
  it('copies the captured Photo target from a compact keyboard-accessible menu and reports failures', async () => {
    const viewport = $('[data-testid="atlas-viewport"] [role="listbox"]');
    await viewport.click({ button: 'right', x: 0, y: 0 });
    await expect($('[data-testid="photo-context-menu"]')).toBeDisplayed();
    await expect($('[data-testid="photo-context-menu"]')).toHaveText(/photo-0.png/u);
    await mkdir('./artifacts/browser/screenshots', { recursive: true });
    await browser.saveScreenshot('./artifacts/browser/screenshots/photo-context-menu-dark.png');
    await browser.keys('ArrowRight');
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
    await $('[data-testid="photo-action-copyName"]').click();
    await expect($('[data-testid="photo-file-action-status"]')).toHaveText('Nom copié');
    await focusPhoto();
    await browser.keys(['Shift', 'F10', 'NULL']);
    await expect($('[data-testid="photo-context-menu"]')).toBeDisplayed();
    await $('[data-testid="photo-action-copyFile"]').click();
    await expect($('[data-testid="photo-file-action-status"]')).toHaveText('Fichier copié');
    await focusPhoto();
    await browser.keys(['Shift', 'F10', 'NULL']);
    await $('[data-testid="photo-action-copyImage"]').click();
    await expect($('[data-testid="photo-file-action-status"]')).toHaveText('Image copiée');
    const actions = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getPhotoFileActions') : null;
      if (typeof read !== 'function') throw new Error('Photo action bridge missing');
      const value: unknown = Reflect.apply(read, bridge, []);
      if (!Array.isArray(value)) throw new Error('Invalid Photo action history');
      return value.map((entry: unknown) => {
        if (!entry || typeof entry !== 'object') throw new Error('Invalid Photo action');
        return {
          action: String(Reflect.get(entry, 'action')),
          locationKey: String(Reflect.get(entry, 'locationKey')),
        };
      });
    });
    expect(actions?.map(({ action }) => action)).toEqual(['copyName', 'copyFile', 'copyImage']);
    expect(actions?.every(({ locationKey }) => locationKey === '89000000-0000-4000-8000-000000000020')).toBe(
      true,
    );
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const fail = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'failPhotoFileActions') : null;
      if (typeof fail !== 'function') throw new Error('Photo action bridge missing');
      Reflect.apply(fail, bridge, [true]);
    });
    await focusPhoto();
    await browser.keys(['Shift', 'F10', 'NULL']);
    await $('[data-testid="photo-action-copyName"]').click();
    await expect($('[data-testid="photo-file-action-status"]')).toHaveText(/Action impossible/u);
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    await $('button[aria-label="Fermer la confirmation"]').click();
    await $('[data-testid="viewer-options-trigger"]').click();
    await $('[data-testid="theme-toggle"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'light');
    await focusPhoto();
    await browser.keys(['Shift', 'F10', 'NULL']);
    await browser.saveScreenshot('./artifacts/browser/screenshots/photo-context-menu-light.png');
    await browser.keys('Escape');
  });

  it('keeps a double click owned by the color picker', async () => {
    await focusPhoto();
    await browser.keys('p');
    await $('[data-testid="atlas-viewport"] [role="listbox"]').doubleClick();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-focus-inspect', 'fit');
    await expect($('[data-testid="photo-pixel-inspection"]')).toBeDisplayed();
  });
  it('shows the non-destructive edit controls and accurately describes browser availability', async () => {
    if (!(await $('[data-testid="atlas-inspector"]').isDisplayed()))
      await $('[data-testid="inspector-toggle"]').click();
    await $('[data-testid="photo-edit-controls"]').scrollIntoView();
    await $('[data-testid="photo-edit-controls"]').waitForDisplayed();
    await expect($('[data-testid="photo-edit-exposure"]')).toHaveAttribute('aria-label', 'Exposition');
    await expect($('[data-testid="photo-edit-exposure"]')).toBeDisabled();
    await expect($('[data-testid="photo-export-copy"]')).toBeDisabled();
    await $('[data-testid="photo-edit-preservation-hint"]').scrollIntoView();
    await expect($('[data-testid="photo-edit-preservation-hint"]')).toHaveText(
      /préservent le fichier source/u,
    );
    await expect($('[data-testid="photo-playback"]')).not.toExist();
  });
});
