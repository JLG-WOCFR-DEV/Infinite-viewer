import { expect } from '@wdio/globals';

import { showBalancedChrome } from '../../viewer-ui-support';

interface NativeMenuSnapshotItem {
  readonly id: string;
  readonly enabled: boolean;
}

async function readNativeMenuSnapshot(): Promise<ReadonlyArray<NativeMenuSnapshotItem>> {
  const snapshot = await browser.tauri.execute(async ({ core }) => core.invoke('native_menu_snapshot'));
  if (!snapshot || typeof snapshot !== 'object') throw new TypeError('Missing native menu snapshot');
  const items = Reflect.get(snapshot, 'items');
  if (!Array.isArray(items)) throw new TypeError('Native menu snapshot has no items');
  return items.map((item) => {
    if (!item || typeof item !== 'object') throw new TypeError('Native menu item is not an object');
    const id = Reflect.get(item, 'id');
    const enabled = Reflect.get(item, 'enabled');
    if (typeof id !== 'string' || typeof enabled !== 'boolean') {
      throw new TypeError('Native menu item is missing id or enabled');
    }
    return { id, enabled };
  });
}

function itemById(items: ReadonlyArray<NativeMenuSnapshotItem>, id: string): NativeMenuSnapshotItem {
  const found = items.find((item) => item.id === id);
  if (!found) throw new Error(`Missing native menu item ${id}`);
  return found;
}

describe('native application menu', () => {
  it('installs the File menu before a library is open', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    const items = await readNativeMenuSnapshot();
    expect(itemById(items, 'openImage').enabled).toBe(true);
    expect(itemById(items, 'openFolder').enabled).toBe(true);
    expect(itemById(items, 'reveal').enabled).toBe(false);
    expect(itemById(items, 'trash').enabled).toBe(false);
    expect(itemById(items, 'undoTrash').enabled).toBe(false);
  });

  it('enables reveal after an image is selected and keeps undo-trash off in Grid', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await showBalancedChrome();
    const samples = $('[data-testid="atlas-empty-open-samples"]');
    if (await samples.isExisting()) await samples.click();
    await expect($('[data-testid="inspector-name"]')).toBeDisplayed();
    await browser.waitUntil(async () => itemById(await readNativeMenuSnapshot(), 'reveal').enabled, {
      timeout: 5_000,
      timeoutMsg: 'Native reveal command stayed disabled after a library image was selected',
    });
    const items = await readNativeMenuSnapshot();
    expect(itemById(items, 'reveal').enabled).toBe(true);
    expect(itemById(items, 'trash').enabled).toBe(true);
    expect(itemById(items, 'undoTrash').enabled).toBe(false);
  });
});
