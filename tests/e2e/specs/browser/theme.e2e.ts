import { AxeBuilder } from '@axe-core/webdriverio';
import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';

import { chooseViewerOption, expandBrowseFilters } from '../../viewer-ui-support';

async function inspectTheme(theme: 'dark' | 'light'): Promise<void> {
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', theme);
  const dimensions = await browser.execute(() => {
    const toolbar = document.querySelector('[data-testid="atlas-toolbar"]');
    const sidebar = document.querySelector('[data-testid="atlas-sidebar"]');
    if (!(toolbar instanceof HTMLElement) || !(sidebar instanceof HTMLElement)) {
      throw new TypeError('Missing chrome');
    }
    return {
      toolbarWidth: toolbar.clientWidth,
      toolbarContentWidth: toolbar.scrollWidth,
      sidebarWidth: sidebar.clientWidth,
      sidebarContentWidth: sidebar.scrollWidth,
    };
  });
  expect(dimensions.toolbarContentWidth).toBe(dimensions.toolbarWidth);
  expect(dimensions.sidebarContentWidth).toBe(dimensions.sidebarWidth);
  await browser.saveScreenshot(`./artifacts/browser/screenshots/u1-${theme}-minimum.png`);
  await $('[data-testid="viewer-options-trigger"]').click();
  const result = await new AxeBuilder({ client: browser })
    .include('[data-testid="atlas-app"]')
    .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
    .analyze();
  expect(result.violations).toEqual([]);
  await browser.saveScreenshot(`./artifacts/browser/screenshots/u1-${theme}-menu.png`);
  await browser.keys('Escape');
}

describe('macOS gallery theme', () => {
  beforeEach(async () => {
    await browser.url('/');
    await browser.execute(() => {
      localStorage.removeItem('infinite-viewer.ui-preferences.v1');
      localStorage.removeItem('infinite-viewer.interface-mode');
    });
    await browser.url('/');
    await browser.setWindowSize(1440, 1000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });

  it('keeps secondary commands discoverable and restores keyboard focus after Escape', async () => {
    const app = $('[data-testid="atlas-app"]');
    const trigger = $('[data-testid="viewer-options-trigger"]');
    await expect(app).toHaveAttribute('data-font-family', 'system');
    await expect($('[data-testid="theme-toggle"]')).not.toExist();
    await expect($('[data-testid="preferences-trigger"]')).toBeDisplayed();
    await trigger.click();
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();
    await expect($('[data-testid="camera-reset"]')).toBeDisplayed();
    const primary = await browser.execute(() => (/Mac/.test(navigator.platform) ? 'Meta' : 'Control'));
    await browser.keys([primary, 'k']);
    await expect($('[data-testid="command-palette"]')).not.toExist();
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();
    await browser.keys('Escape');
    await expect($('[data-testid="viewer-options-menu"]')).not.toBeDisplayed();
    await expect(trigger).toBeFocused();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
    await browser.keys('Enter');
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();
    await browser.keys(['ArrowDown', 'ArrowDown']);
    await expect($('[data-testid="theme-toggle"]')).toBeFocused();
    await browser.keys('Enter');
    await expect(app).toHaveAttribute('data-theme', 'light');
    await expect(trigger).toBeFocused();
    await browser.url('/');
    await expect(app).toHaveAttribute('data-theme', 'light');
  });

  it('keeps collapsed filters outside the keyboard path and expands them on demand', async () => {
    await expect($('[data-testid="browse-filters-toggle"]')).toHaveAttribute('aria-expanded', 'false');
    await expect($('[data-testid="filter-rating-4"]')).not.toBeDisplayed();
    await expandBrowseFilters();
    await expect($('[data-testid="filter-rating-4"]')).toBeDisplayed();
    await expect($('[data-testid="filter-result"]')).toHaveText('0/0');
    await $('[data-testid="browse-filters-toggle"]').click();
    await expect($('[data-testid="filter-result"]')).toHaveText('');
  });

  it('names grid density separately from canvas zoom', async () => {
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-balanced"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="zoom-in"]')).toHaveAttribute('aria-label', 'Agrandir les vignettes');
    await expect($('[data-testid="zoom-out"]')).toHaveAttribute('aria-label', 'Réduire les vignettes');
    await expect($('[data-testid="thumbnail-size-value"]')).toHaveText('×1.0');
    await $('[data-testid="layout-canvas"]').click();
    await expect($('[data-testid="zoom-in"]')).toHaveAttribute('aria-label', 'Zoomer');
    await expect($('[data-testid="thumbnail-size-value"]')).not.toExist();
    await $('[data-testid="layout-grid"]').click();
    await expect($('[data-testid="thumbnail-size-value"]')).toHaveText('×1.0');
  });

  it('keeps keyboard focus inside preferences and restores the trigger', async () => {
    const trigger = $('[data-testid="preferences-trigger"]');
    await trigger.click();
    const panel = $('[data-testid="preferences-panel"]');
    await expect(panel).toBeDisplayed();
    await expect($('[data-testid="preferences-tab-appearance"]')).toBeFocused();
    await browser.keys('Tab');
    await browser.keys('Enter');
    await expect($('[data-testid="viewer-options-menu"]')).not.toExist();
    await expect(panel).toBeDisplayed();
    await browser.keys(['Shift', 'Tab']);
    await browser.keys('Escape');
    await expect(panel).not.toBeDisplayed();
    await expect(trigger).toBeFocused();
    await trigger.click();
    await expect(panel).toBeDisplayed();
    await $('[data-testid="preferences-done"]').click();
    await expect(panel).not.toBeDisplayed();
    await expect(trigger).toBeFocused();
  });

  it('keeps the light and dark chrome accessible at minimum size with enlarged text', async () => {
    await browser.execute(() => {
      localStorage.setItem('infinite-viewer.ui-preferences.v1', JSON.stringify({ fontScale: 1.3 }));
    });
    await browser.url('/');
    await browser.setWindowSize(1024, 700);
    await mkdir('./artifacts/browser/screenshots', { recursive: true });

    await inspectTheme('dark');
    await $('[data-testid="preferences-trigger"]').click();
    await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();
    await expect($('[data-testid="preferences-tab-appearance"]')).toBeFocused();
    await browser.keys('Escape');
    await expect($('[data-testid="preferences-panel"]')).not.toBeDisplayed();
    await chooseViewerOption('theme-toggle');
    await inspectTheme('light');
  });
});
