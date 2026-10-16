import { expect } from '@wdio/globals';
import { decodeSourceQueryView } from './source-query-view-support';

export async function readView() {
  return decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      if (typeof read !== 'function' || typeof context !== 'function') throw new Error('Missing source view');
      return { assets: Reflect.apply(read, bridge, []), query: Reflect.apply(context, bridge, []) };
    }),
  );
}
export async function command(id: 'move-to-trash' | 'undo-trash') {
  await $('[data-testid="command-palette-trigger"]').click();
  await $('[data-testid="command-palette-input"]').setValue('corbeille');
  await $(`[data-testid="command-${id}"]`).click();
  await $('[data-testid="command-palette"]').waitForDisplayed({ reverse: true });
}
export async function exerciseSourceFileActions(testFailure = false, restoreFromHistory = false) {
  const before = await readView();
  expect(before.assets).toHaveLength(3);
  const target = before.assets[1]!;
  await browser.execute((id) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const select = Reflect.get(bridge ?? {}, 'selectLocation');
    if (typeof select !== 'function') throw new Error('Missing selection control');
    Reflect.apply(select, bridge, [id]);
  }, target.displayItemId);
  await $('[data-testid="layout-focus"]').click();
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  if (testFailure) {
    await browser.execute((fail) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'failPhotoFileActions');
      if (typeof set !== 'function') throw new Error('Missing failure control');
      Reflect.apply(set, bridge, [fail]);
    }, true);
    await command('move-to-trash');
    await expect($('[data-testid="atlas-context-status"]')).toHaveText(
      expect.stringContaining('La mise à la corbeille a échoué'),
    );
    expect((await readView()).assets).toHaveLength(3);
    await browser.execute((fail) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'failPhotoFileActions');
      if (typeof set !== 'function') throw new Error('Missing failure control');
      Reflect.apply(set, bridge, [fail]);
    }, false);
  }
  await command('move-to-trash');
  await browser.waitUntil(async () => (await readView()).assets.length === 2, { timeout: 120_000 });
  const after = await readView();
  expect(after.query.queryId).toBe(before.query.queryId);
  expect(after.assets.some((row) => row.displayItemId === target.displayItemId)).toBe(false);
  expect(after.assets.map((row) => row.locationKey)).toEqual([
    before.assets[0]!.locationKey,
    before.assets[2]!.locationKey,
  ]);
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  await expect($('[data-testid="inspector-name"]')).toHaveText(before.assets[2]!.fileName);
  if (restoreFromHistory) {
    await $('[data-testid="viewer-options-trigger"]').click();
    await $('[data-testid="trash-history-open"]').click();
    await $('[data-testid="trash-history-panel"]').waitForDisplayed();
    const historyRow = $('[data-testid^="trash-history-row-"]');
    await expect(historyRow).toHaveText(expect.stringContaining(target.fileName));
    await historyRow.$('[data-testid="trash-history-apply"]').click();
    await browser.waitUntil(async () => (await historyRow.getText()).includes('Restauré'), {
      timeout: 120_000,
    });
    await historyRow.$('[data-testid="trash-history-forget"]').click();
    await $('[data-testid="trash-history-confirm-forget"]').click();
    await historyRow.waitForExist({ reverse: true });
    await $('[data-testid="trash-history-close"]').click();
  } else await command('undo-trash');
  await browser.waitUntil(async () => (await readView()).assets.length === 3, { timeout: 120_000 });
  const restored = await readView();
  expect(restored.query.queryId).toBe(before.query.queryId);
  expect(restored.assets.map((row) => row.displayItemId)).toEqual(
    before.assets.map((row) => row.displayItemId),
  );
  expect(restored.assets.map((row) => row.locationKey)).toEqual(before.assets.map((row) => row.locationKey));
  await expect($('[data-testid="inspector-name"]')).toHaveText(before.assets[2]!.fileName);
  await $('[data-testid="photo-return"]').click();
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
  await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
  return { before, restored };
}
