import { expect } from '@wdio/globals';

export async function pressPrimaryKey(key: string): Promise<void> {
  const primary = await browser.execute(() =>
    /Mac|iPhone|iPad/.test(navigator.platform) ? 'Meta' : 'Control',
  );
  await browser.keys([primary, key]);
  await browser.keys('NULL');
}

export async function chooseViewerOption(
  testId: 'interface-mode-toggle' | 'theme-toggle' | 'camera-reset',
): Promise<void> {
  await $('[data-testid="viewer-options-trigger"]').click();
  const menu = $('[data-testid="viewer-options-menu"]');
  await expect(menu).toBeDisplayed();
  await expect(menu).toHaveAttribute('data-open');
  await menu.$(`[data-testid="${testId}"]`).click();
  await expect($('[data-testid="viewer-options-menu"]')).not.toExist();
}

export async function expandBrowseFilters(): Promise<void> {
  const trigger = $('[data-testid="browse-filters-toggle"]');
  if ((await trigger.getAttribute('aria-expanded')) !== 'true') await trigger.click();
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
}

export async function showBalancedChrome(): Promise<void> {
  await $('[data-testid="preferences-trigger"]').click();
  await $('[data-testid="preferences-reset"]').click();
  await $('[data-testid="preferences-tab-interface"]').click();
  await $('[data-testid="preferences-preset-balanced"]').click();
  await $('[data-testid="preferences-done"]').click();
}
