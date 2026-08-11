import { AxeBuilder } from '@axe-core/webdriverio';
import { expect } from '@wdio/globals';

describe('Infinite Viewer browser shell', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });

  it('renders the stable application landmarks', async () => {
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-sidebar"]')).toExist();
    await expect($('[data-testid="atlas-viewport"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-inspector"]')).toExist();
    await expect($('[data-testid="atlas-status"]')).toBeDisplayed();
  });

  it('switches Grid and Canvas deterministically', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
  });

  it('keeps resting chrome flat and reserves fill for active state', async () => {
    const restingChrome = await browser.execute(() => {
      const selectors = [
        '[data-testid="atlas-toolbar"]',
        '[data-testid="layout-switcher"]',
        '[data-testid="command-palette-trigger"]',
        '[data-testid="app-mark"]',
        '[data-testid="atlas-sidebar"]',
        '[data-testid="atlas-inspector"]',
        '[data-testid="atlas-status"]',
      ];
      return selectors.map((selector) => {
        const element = document.querySelector(selector);
        if (!(element instanceof HTMLElement)) throw new TypeError(`Missing ${selector}`);
        const style = getComputedStyle(element);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
    });
    expect(
      restingChrome.every(
        ({ backgroundColor }) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    expect(restingChrome.every(({ borderWidth }) => borderWidth === '0px')).toBe(true);

    const modeBackgrounds = await browser.execute(() =>
      [...document.querySelectorAll('[data-testid^="layout-"]')]
        .filter((element): element is HTMLButtonElement => element instanceof HTMLButtonElement)
        .map((button) => ({
          active: button.getAttribute('aria-pressed') === 'true',
          backgroundColor: getComputedStyle(button).backgroundColor,
        })),
    );
    expect(modeBackgrounds.filter(({ active }) => active)).toHaveLength(1);
    expect(modeBackgrounds.find(({ active }) => active)?.backgroundColor).not.toMatch(
      /transparent|rgba\(0, 0, 0, 0\)/,
    );
    expect(
      modeBackgrounds
        .filter(({ active }) => !active)
        .every(
          ({ backgroundColor }) =>
            backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
        ),
    ).toBe(true);
    const inspectorSurfaces = await browser.execute(() => {
      const inspector = document.querySelector('[data-testid="atlas-inspector"]');
      if (!(inspector instanceof HTMLElement)) throw new TypeError('Missing inspector');
      return [...inspector.children].map((child) => {
        const style = getComputedStyle(child);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
    });
    expect(
      inspectorSurfaces.every(
        ({ backgroundColor, borderWidth }) =>
          (backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent') &&
          borderWidth === '0px',
      ),
    ).toBe(true);

    await $('[data-testid="command-palette-trigger"]').click();
    const paletteSurfaces = await browser.execute(() => {
      const palette = document.querySelector('[data-testid="command-palette"]');
      const header = palette?.querySelector('div');
      if (!(palette instanceof HTMLElement) || !(header instanceof HTMLElement)) {
        throw new TypeError('Missing command palette surface');
      }
      const controls = [...palette.querySelectorAll('button')].map((button) => {
        const style = getComputedStyle(button);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
      const paletteStyle = getComputedStyle(palette);
      const headerStyle = getComputedStyle(header);
      return {
        palette: { backgroundColor: paletteStyle.backgroundColor },
        header: { borderBottomWidth: headerStyle.borderBottomWidth },
        controls,
      };
    });
    expect(paletteSurfaces.palette.backgroundColor).not.toMatch(/transparent|rgba\(0, 0, 0, 0\)/);
    expect(paletteSurfaces.header.borderBottomWidth).toBe('0px');
    expect(
      paletteSurfaces.controls.every(
        ({ backgroundColor, borderWidth }) =>
          (backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent') &&
          borderWidth === '0px',
      ),
    ).toBe(true);
    await browser.keys('Escape');
  });

  it('opens and filters the command palette', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const input = $('[data-testid="command-palette-input"]');
    await input.setValue('Canvas');
    await expect($('button*=Passer en canvas')).toBeDisplayed();
  });

  it('explains how to enable library search when no folder is indexed', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await $('[data-testid="command-palette-input"]').setValue('bretagne');
    const results = $('[data-testid="library-search-results"]');
    await expect(results).toBeDisplayed();
    await expect(results).toHaveText(expect.stringContaining('Ajoutez d’abord un dossier'));
  });

  it('supports the keyboard command-palette path and escape dismissal', async () => {
    await browser.keys(['Control', 'k']);
    const palette = $('[data-testid="command-palette"]');
    await expect(palette).toBeDisplayed();
    await expect(palette).toHaveAttribute('role', 'dialog');
    await browser.keys('Escape');
    await expect(palette).not.toBeDisplayed();
  });

  it('has no automated WCAG A/AA violations in the React chrome', async () => {
    const results = await new AxeBuilder({ client: browser })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(results.violations).toEqual([]);
  });

  it('toggles the visual theme without reloading', async () => {
    const app = $('[data-testid="atlas-app"]');
    const before = await app.getAttribute('data-theme');
    expect(before).not.toBeNull();
    if (before === null) throw new TypeError('The app theme attribute is missing');
    await $('[data-testid="theme-toggle"]').click();
    await expect(app).not.toHaveAttribute('data-theme', before);
  });
});
