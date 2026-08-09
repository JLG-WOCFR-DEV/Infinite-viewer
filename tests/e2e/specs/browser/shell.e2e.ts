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
