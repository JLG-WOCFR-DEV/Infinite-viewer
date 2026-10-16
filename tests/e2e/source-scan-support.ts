import { expect } from '@wdio/globals';

export async function openSourceScanMenu(recursive: boolean): Promise<void> {
  const trigger = $('[data-testid="source-scan-options"]');
  await trigger.waitForEnabled();
  if (!(await $('[data-testid="source-scan-menu"]').isDisplayed())) await trigger.click();
  const item = $('[data-testid="source-scan-recursive"]');
  await item.waitForEnabled();
  await expect(item).toHaveAttribute('aria-checked', recursive ? 'true' : 'false');
}

export async function toggleSourceScanScope(wasRecursive: boolean): Promise<void> {
  await openSourceScanMenu(wasRecursive);
  await $('[data-testid="source-scan-recursive"]').click();
  await $('[data-testid="source-scan-options"]').waitForEnabled();
}

export async function expectSourceScopeSelection(
  name: string,
  expectedLocation: string,
  residentCount: number,
): Promise<void> {
  await expect($('[data-testid="inspector-name"]')).toHaveText(name);
  await browser.waitUntil(
    () =>
      browser.execute(
        ({ location, count }) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') return false;
          const selection = Reflect.get(bridge, 'getSelection');
          const assets = Reflect.get(bridge, 'getBrowseAssets');
          if (typeof selection !== 'function' || typeof assets !== 'function') return false;
          const selected = Reflect.apply(selection, bridge, []);
          const resident = Reflect.apply(assets, bridge, []);
          return (
            Reflect.get(selected ?? {}, 'selectedLocationKey') === location &&
            Array.isArray(resident) &&
            resident.length === count
          );
        },
        { location: expectedLocation, count: residentCount },
      ),
    {
      timeoutMsg: 'Source rescan did not preserve the selection and refresh its browse page',
    },
  );
}
