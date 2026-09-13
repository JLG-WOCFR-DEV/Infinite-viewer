import { expect } from '@wdio/globals';

import { registerKeyboardOwnershipTests, showBalancedChrome } from '../../keyboard-ownership-support';

registerKeyboardOwnershipTests(async () => {
  await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
  await showBalancedChrome();
  const samples = $('[data-testid="atlas-empty-open-samples"]');
  if (await samples.isExisting()) await samples.click();
  await expect($('[data-testid="inspector-name"]')).toBeDisplayed();
});
