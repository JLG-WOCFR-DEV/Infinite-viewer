import { expect } from '@wdio/globals';
import { expandBrowseFilters } from './viewer-ui-support';
import { decodeSourceQueryView } from './source-query-view-support';

/** Exercises the production palette and return controls in both WebView and browser. */
export async function exerciseSourceSearchReturn(finishReturn = true): Promise<void> {
  await browser.waitUntil(() =>
    browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const rows = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
      return Array.isArray(rows) && rows.length === 3;
    }),
  );
  const initial = decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const select = Reflect.get(bridge ?? {}, 'selectLocation');
      if (typeof read !== 'function' || typeof context !== 'function' || typeof select !== 'function')
        throw new Error('Missing source search controls');
      const assets = Reflect.apply(read, bridge, []);
      if (!Array.isArray(assets)) throw new Error('Missing source search assets');
      const alpha = assets.find((asset) => Reflect.get(asset ?? {}, 'fileName') === 'Alpha.png');
      Reflect.apply(select, bridge, [Reflect.get(alpha ?? {}, 'displayItemId')]);
      return { assets, query: Reflect.apply(context, bridge, []) };
    }),
  );
  const alpha = initial.assets.find((asset) => asset.fileName === 'Alpha.png')!;
  const beta = initial.assets.find((asset) => asset.fileName === 'Beta.png')!;
  const gamma = initial.assets.find((asset) => asset.fileName === 'Gamma.png')!;
  await $('[data-testid="inspector-favorite"]').click();
  await expandBrowseFilters();
  await $('[data-testid="filter-favorite"]').click();
  await expect($('[data-testid="library-total"]')).toHaveText('1');
  await expect($('[data-testid="inspector-name"]')).toHaveText('Alpha.png');
  await $('[data-testid="command-palette-trigger"]').click();
  const input = $('[data-testid="command-palette-input"]');
  await input.setValue('Gamma');
  await expect($('[data-testid="search-scope-active"]')).toHaveAttribute('aria-pressed', 'true');
  await $('[data-testid="search-scope-offer-library"]').waitForDisplayed();
  await expect($('[data-testid="library-search-result"]')).not.toExist();
  await $('[data-testid="search-scope-library"]').click();
  const result = $('[data-testid="library-search-result"]');
  await result.waitForDisplayed();
  await expect($('[data-testid="search-scope-library"]')).toHaveText('Toutes les sources');
  await expect(result).toHaveText(expect.stringContaining('Gamma · Gamma.png'));
  await result.click();
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
  await expect($('[data-testid="inspector-name"]')).toHaveText('Gamma.png');
  await browser.waitUntil(() =>
    browser.execute((expected) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSelection');
      return (
        typeof read === 'function' &&
        Reflect.get(Reflect.apply(read, bridge, []) ?? {}, 'selectedLocationKey') === expected
      );
    }, gamma.displayItemId),
  );
  if (!finishReturn) return;
  await $('[data-testid="focus-navigate-previous"]').click();
  await browser.waitUntil(() =>
    browser.execute((expected) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSelection');
      return (
        typeof read === 'function' &&
        Reflect.get(Reflect.apply(read, bridge, []) ?? {}, 'selectedLocationKey') === expected
      );
    }, beta.displayItemId),
  );
  await $('[data-testid="photo-return"]').click();
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
  await expect($('[data-testid="library-total"]')).toHaveText('1');
  await expect($('[data-testid="filter-favorite"]')).toHaveAttribute('aria-pressed', 'true');
  await expect($('[data-testid="inspector-name"]')).toHaveText('Alpha.png');
  const restored = await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
    const selection = Reflect.get(bridge ?? {}, 'getSelection');
    if (typeof context !== 'function' || typeof selection !== 'function')
      throw new Error('Missing return controls');
    return { context: Reflect.apply(context, bridge, []), selection: Reflect.apply(selection, bridge, []) };
  });
  expect(Reflect.get(restored.context ?? {}, 'queryId')).toBe(initial.query.queryId);
  expect(Reflect.get(restored.selection ?? {}, 'selectedLocationKeys')).toEqual([alpha.displayItemId]);
}

/** Explicitly isolates the fixture in the runner's shared, temporary native profile. */
export async function clearNativeSourceSearchChoices(): Promise<void> {
  await browser.tauri.execute(async ({ core }) => {
    const sources = await core.invoke('library_list_chosen_sources');
    if (!Array.isArray(sources)) throw new Error('Missing chosen source fixture state');
    await Promise.all(
      sources.map((source) =>
        core.invoke('library_remove_chosen_source', {
          rootId: Reflect.get(source ?? {}, 'rootId'),
        }),
      ),
    );
  });
}

export async function openNativeSourceSearchFixture(): Promise<string[]> {
  let roots: string[] = [];
  await browser.waitUntil(async () => {
    const sources = await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources'));
    if (!Array.isArray(sources) || sources.length !== 3) return false;
    roots = sources.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
    return browser.tauri.execute(async ({ core }, ids) => {
      const pages = await Promise.all(
        ids.map((rootId: string) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 20 })),
      );
      return pages.every((page) => Reflect.get(page ?? {}, 'total') === 1);
    }, roots);
  });
  await browser.tauri.execute(async ({ core }, ids) => {
    const pages = await Promise.all(
      ids.map((rootId: string) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 20 })),
    );
    const assets = pages.flatMap((page) => {
      const rows = Reflect.get(page ?? {}, 'assets');
      if (!Array.isArray(rows) || rows.length !== 1) throw new Error('Incomplete source search fixture');
      return rows.map((row) => ({
        assetId: Reflect.get(row ?? {}, 'assetId'),
        rating: 0,
        favorite: false,
        label: null,
      }));
    });
    await core.invoke('library_update_classifications', { payload: { assets } });
  }, roots);
  // Reopen through the chrome so the accepted metadata revision includes the fixture reset.
  const root = $(`[data-testid="library-source-${roots[0]}"]`);
  await root.click();
  await expect(root).toHaveAttribute('aria-current', 'page');
  await $('[data-testid="library-all-sources"]').waitForEnabled();
  await $('[data-testid="library-all-sources"]').click();
  return roots;
}
