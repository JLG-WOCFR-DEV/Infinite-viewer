import { expect } from '@wdio/globals';

import { pressPrimaryKey, showBalancedChrome } from './viewer-ui-support';

export { showBalancedChrome };

async function focusViewport(): Promise<void> {
  await browser.execute(() => {
    const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
    surface.focus();
  });
}

/** Dispatch on `window` so Photo inspect keys do not depend on WebDriver's active element. */
async function dispatchWindowKey(
  key: 'z' | '0' | '1',
  primary = false,
): Promise<{
  readonly defaultPrevented: boolean;
  readonly layout: string | null;
  readonly inspect: string | null;
  readonly menu: string | null;
  readonly active: string | null;
}> {
  return browser.execute(
    (keyName: 'z' | '0' | '1', usePrimary: boolean) => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (surface instanceof HTMLElement) surface.focus();
      const event = new KeyboardEvent('keydown', {
        key: keyName,
        code: keyName === 'z' ? 'KeyZ' : keyName === '1' ? 'Digit1' : 'Digit0',
        bubbles: true,
        cancelable: true,
        composed: true,
        ctrlKey: usePrimary && !/Mac|iPhone|iPad/.test(navigator.platform),
        metaKey: usePrimary && /Mac|iPhone|iPad/.test(navigator.platform),
      });
      window.dispatchEvent(event);
      const app = document.querySelector('[data-testid="atlas-app"]');
      const menu = document.querySelector('[role="menu"][data-open]');
      const active = document.activeElement;
      return {
        defaultPrevented: event.defaultPrevented,
        layout: app?.getAttribute('data-layout-mode') ?? null,
        inspect: app?.getAttribute('data-focus-inspect') ?? null,
        menu: menu instanceof HTMLElement ? (menu.getAttribute('data-testid') ?? menu.tagName) : null,
        active:
          active instanceof HTMLElement
            ? `${active.tagName}:${active.getAttribute('data-testid') ?? ''}:${active.getAttribute('role') ?? ''}`
            : null,
      };
    },
    key,
    primary,
  );
}

export function registerKeyboardOwnershipTests(prepareLibrary: () => Promise<void>): void {
  describe('viewport keyboard ownership', () => {
    beforeEach(prepareLibrary);

    it('opens image search with primary+F and restores commands with primary+K', async () => {
      await focusViewport();
      await pressPrimaryKey('f');
      await expect($('[data-testid="command-palette"]')).toHaveAttribute(
        'aria-label',
        'Rechercher des images',
      );
      await expect($('[data-testid="command-palette-input"]')).toBeFocused();
      await expect($('[data-testid="command-open-image"]')).not.toExist();
      await browser.keys('Escape');
      await expect($('[data-testid="command-palette"]')).not.toExist();
      await pressPrimaryKey('k');
      await expect($('[data-testid="command-palette"]')).toHaveAttribute(
        'aria-label',
        'Palette de commandes',
      );
      await $('[data-testid="command-palette-input"]').setValue('Ouvrir une image');
      await expect($('[data-testid="command-open-image"]')).toBeDisplayed();
      await browser.keys('Escape');
    });

    it('keeps Command+Z inside an inspector note', async () => {
      const field = $('[data-testid="inspector-note"]');
      await expect(field).toBeDisplayed();
      await field.click();
      await expect(field).toBeFocused();
      await pressPrimaryKey('z');
      await expect(field).toBeFocused();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
    });

    it('opens preferences using the semantic comma on an AZERTY keyboard', async () => {
      await browser.execute(() => {
        const mac = /Mac|iPhone|iPad/.test(navigator.platform);
        window.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: ',',
            code: 'KeyM',
            metaKey: mac,
            ctrlKey: !mac,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
      await expect($('[data-testid="preferences-tab-shortcuts"]')).toBeDisplayed();
      await $('[data-testid="preferences-done"]').click();
    });

    it('rejects reserved F11 while recording instead of storing an unusable shortcut', async () => {
      await $('[data-testid="preferences-trigger"]').click();
      await $('[data-testid="preferences-tab-shortcuts"]').click();
      const record = $('[data-testid="shortcut-toggleFavorite"]');
      await record.click();
      await browser.execute(() =>
        window.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: 'F11',
            code: 'F11',
            bubbles: true,
            cancelable: true,
          }),
        ),
      );
      await expect(record).toHaveAttribute('aria-pressed', 'true');
      await expect($('[role="alert"]')).toHaveText(expect.stringContaining('Plein écran'));
      await browser.keys('Escape');
      await expect(record).toHaveText('F');
      await $('[data-testid="preferences-done"]').click();
    });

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

    it('toggles Photo between fit and 100 % with Z, primary+1/0 and double-click', async () => {
      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-grid"]').click();
      await focusViewport();
      await browser.keys('Enter');
      await expect(app).toHaveAttribute('data-layout-mode', 'focus');
      await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
      await expect($('[data-testid="focus-fit"]')).toHaveAttribute(
        'aria-label',
        expect.stringContaining('Z'),
      );

      const toggled = await dispatchWindowKey('z');
      if (!toggled.defaultPrevented) {
        throw new Error(`Z was not claimed by Photo inspect shortcuts: ${JSON.stringify(toggled)}`);
      }
      await expect(app).toHaveAttribute('data-focus-inspect', 'actual');
      await expect(app).toHaveAttribute('data-inspect-immersive', 'true');
      await dispatchWindowKey('z');
      await expect(app).toHaveAttribute('data-focus-inspect', 'fit');

      await dispatchWindowKey('1', true);
      await expect(app).toHaveAttribute('data-focus-inspect', 'actual');
      await dispatchWindowKey('0', true);
      await expect(app).toHaveAttribute('data-focus-inspect', 'fit');

      const surface = $('[data-testid="atlas-viewport"] [role="listbox"]');
      await surface.doubleClick();
      await expect(app).toHaveAttribute('data-focus-inspect', 'actual');
      await surface.doubleClick();
      await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
      await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    });

    it('executes a recorded explicit Control rotation exactly once', async () => {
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
