import { expect } from '@wdio/globals';

import { registerKeyboardOwnershipTests, showBalancedChrome } from '../../keyboard-ownership-support';

registerKeyboardOwnershipTests(async () => {
  await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
  // Base UI focuses the search field on the next frame. A hidden WebView never
  // produces that frame, so the field stays unfocused until the window is visible.
  await browser.tauri.execute(async ({ core }) => {
    const payload = { label: 'main' };
    await core.invoke('plugin:window|unminimize', payload);
    await core.invoke('plugin:app|app_show');
    await core.invoke('plugin:window|show', payload);
    await core.invoke('viewport_e2e_present');
  });
  await browser.waitUntil(async () => browser.execute(() => document.visibilityState === 'visible'), {
    timeout: 5_000,
    interval: 50,
    timeoutMsg: 'The native window is occluded, so the search field cannot take focus.',
  });
  await showBalancedChrome();
  const samples = $('[data-testid="atlas-empty-open-samples"]');
  if (await samples.isExisting()) await samples.click();
  await expect($('[data-testid="inspector-name"]')).toBeDisplayed();
});
