import { expect } from '@wdio/globals';

import { showBalancedChrome } from './viewer-ui-support';

export { showBalancedChrome };

async function focusViewport(): Promise<void> {
  await browser.execute(() => {
    const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
    surface.focus();
  });
}

export function registerKeyboardOwnershipTests(prepareLibrary: () => Promise<void>): void {
  describe('viewport keyboard ownership', () => {
    beforeEach(prepareLibrary);

    it('uses the configured Focus key through the real listbox event path', async () => {
      await $('[data-testid="preferences-trigger"]').click();
      await $('[data-testid="preferences-tab-shortcuts"]').click();
      const record = $('[data-testid="shortcut-enterFocus"]');
      await record.click();
      await expect(record).toHaveAttribute('aria-pressed', 'true');
      await browser.keys('v');
      await expect(record).toHaveText('V');
      await $('[data-testid="preferences-done"]').click();
      await $('[data-testid="layout-grid"]').click();
      await focusViewport();
      await browser.keys('Enter');
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
      await browser.keys('v');
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await focusViewport();
      await browser.keys('Escape');
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
    });

    it('applies a crop with Enter without opening Focus, and protects nested editors', async () => {
      await $('[data-testid="layout-grid"]').click();
      await $('[data-testid="geometry-crop-free"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
      await browser.execute(() => {
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
        const editor = document.createElement('div');
        editor.contentEditable = 'true';
        editor.dataset['testid'] = 'crop-keyboard-editor';
        const child = document.createElement('span');
        child.contentEditable = 'false';
        child.tabIndex = 0;
        editor.append(child);
        surface.append(editor);
        child.focus();
      });
      await browser.keys('Escape');
      await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
      await browser.execute(() => document.querySelector('[data-testid="crop-keyboard-editor"]')?.remove());
      await focusViewport();
      await browser.keys('Enter');
      await expect($('[data-testid="geometry-crop-apply"]')).not.toExist();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
      await focusViewport();
      await browser.keys('Enter');
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    });

    it('executes a recorded primary-modified rotation exactly once', async () => {
      const initial = await $('[data-testid="inspector-rotation-value"]').getText();
      const expected = `${(Number.parseInt(initial, 10) + 90) % 360}°`;
      await $('[data-testid="preferences-trigger"]').click();
      await $('[data-testid="preferences-tab-shortcuts"]').click();
      const record = $('[data-testid="shortcut-rotateClockwise"]');
      await record.click();
      await expect(record).toHaveAttribute('aria-pressed', 'true');
      await browser.keys(['Control', 'r']);
      await browser.keys('NULL');
      await expect(record).toHaveAttribute('aria-pressed', 'false');
      await $('[data-testid="preferences-done"]').click();
      await focusViewport();
      await browser.keys(['Control', 'r']);
      await browser.keys('NULL');
      await expect($('[data-testid="inspector-rotation-value"]')).toHaveText(expected);
    });
  });
}
