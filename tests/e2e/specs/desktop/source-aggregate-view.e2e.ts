import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { decodeSourceQueryView } from '../../source-query-view-support';

describe('production aggregate source view', () => {
  it('opens real chosen folders through the sidebar and keeps global Photo navigation and classification in that scope', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-aggregate-view-'));
    const paths = ['first', 'second', 'third'].map((name) => join(directory, name));
    const names = ['image10.png', 'image2.png', 'image1.png'];
    const original = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(paths.map((path) => mkdir(path)));
      await Promise.all(paths.map((path, index) => writeFile(join(path, names[index]!), original)));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await browser.tauri.execute(
        ({ core }, path) => core.invoke('viewer_e2e_open_path', { path }),
        join(paths[0]!, names[0]!),
      );
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      const grant = await browser.tauri.execute(
        ({ core }, folders) => core.invoke('library_e2e_grant_folders', { paths: folders }),
        paths,
      );
      await browser.execute((token) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing opaque source picker control');
        Reflect.apply(choose, bridge, [token]);
      }, grant);
      await $('[data-testid="library-add-folder"]').click();
      await $('[data-testid="library-all-sources"]').waitForEnabled();
      await expect($('[data-testid="library-all-sources"] > span:last-child')).toHaveText('3');
      await $('[data-testid="library-all-sources"]').click();
      await browser.waitUntil(() =>
        browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const assets = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
          const rows = typeof assets === 'function' ? Reflect.apply(assets, bridge, []) : null;
          return (
            typeof assets === 'function' &&
            typeof context === 'function' &&
            Reflect.apply(context, bridge, []) !== null &&
            Array.isArray(rows) &&
            rows.length === 3
          );
        }),
      );
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      expect(await browser.tauri.execute(({ core }) => core.invoke('viewer_snapshot'))).toBeNull();
      const initialProof = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
        const select = Reflect.get(bridge ?? {}, 'selectLocation');
        if (typeof read !== 'function' || typeof context !== 'function' || typeof select !== 'function')
          throw new Error('Missing query view controls');
        const assets = Reflect.apply(read, bridge, []);
        if (!Array.isArray(assets)) throw new Error('Missing query assets');
        Reflect.apply(select, bridge, [Reflect.get(assets[0] ?? {}, 'displayItemId')]);
        return { assets, query: Reflect.apply(context, bridge, []) };
      });
      const initial = decodeSourceQueryView(initialProof);
      expect(initial.assets.map((asset) => asset.fileName)).toEqual([
        'image1.png',
        'image2.png',
        'image10.png',
      ]);
      expect(initial.assets.map((asset: { rootId: string }) => asset.rootId)).toEqual(
        initial.query.sourceIds.toReversed(),
      );
      expect(
        initial.assets.every(
          (asset: { rootId: string; locationKey: string; displayItemId: string }) =>
            asset.rootId !== initial.query.queryId && asset.locationKey !== asset.displayItemId,
        ),
      ).toBe(true);
      await browser.waitUntil(() =>
        browser.tauri.execute(
          async ({ core }, ids) => {
            const grid = await core.invoke('viewport_grid_snapshot');
            const items = Reflect.get(grid ?? {}, 'items');
            return (
              Reflect.get(grid ?? {}, 'total') === ids.length &&
              Array.isArray(items) &&
              ids.every((id: string) => items.some((item) => Reflect.get(item ?? {}, 'locationKey') === id))
            );
          },
          initial.assets.map((asset) => asset.displayItemId),
        ),
      );
      await $('[data-testid="layout-focus"]').click();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await $('[data-testid="focus-navigate-next"]').click();
      await browser.waitUntil(() =>
        browser.execute((expected) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getSelection');
          return (
            typeof read === 'function' &&
            Reflect.get(Reflect.apply(read, bridge, []) ?? {}, 'selectedLocationKey') === expected
          );
        }, initial.assets[1]!.displayItemId),
      );
      await $('[data-testid="inspector-favorite"]').click();
      await browser.waitUntil(async () => {
        return browser.tauri.execute(async ({ core }, rootId) => {
          const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 20 });
          const assets = Reflect.get(page ?? {}, 'assets');
          return Array.isArray(assets) && Reflect.get(assets[0] ?? {}, 'favorite') === true;
        }, initial.query.sourceIds[1]);
      });
      await $('[data-testid="photo-return"]').click();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await $(`[data-testid="source-options-${initial.query.sourceIds[1]}"]`).click();
      await $(`[data-testid="source-remove-${initial.query.sourceIds[1]}"]`).click();
      await browser.waitUntil(() =>
        browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          const assets = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
          return Array.isArray(assets) && assets.length === 2;
        }),
      );
      const retained = await Promise.all(paths.map((path, index) => readFile(join(path, names[index]!))));
      expect(retained.every((bytes) => bytes.equals(original))).toBe(true);
      await browser.tauri.execute(
        async ({ core }, roots) => {
          await Promise.all(
            roots.map((rootId: string) => core.invoke('library_remove_chosen_source', { rootId })),
          );
        },
        initial.query.sourceIds.filter((_id, index) => index !== 1),
      );
    } finally {
      await browser.execute(() => localStorage.removeItem('infinite-viewer.source-query-resume.v1'));
      await rm(directory, { recursive: true, force: true });
    }
  });
});
