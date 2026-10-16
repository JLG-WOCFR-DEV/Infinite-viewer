import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { Schema } from 'effect';
import { SourceQueryPageSchema } from '@infinite-viewer/contracts';
import { assertNativeQueryRenameNamespace } from '../../source-query-rename-support';
import { showBalancedChrome } from '../../viewer-ui-support';
import { clearNativeSourceSearchChoices } from '../../source-search-support';
import { toggleSourceScanScope } from '../../source-scan-support';
import { decodeSourceQueryView } from '../../source-query-view-support';

describe('native rename of overlapping source locations', () => {
  it('renames and undoes through the panel while preserving the parent alias and aggregate identities', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-rename-'));
    const parent = join(directory, 'parent');
    const child = join(parent, 'child');
    const copy = join(directory, 'copy');
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    let roots: string[] = [];
    try {
      await mkdir(child, { recursive: true });
      await mkdir(copy);
      await writeFile(join(child, 'before.png'), bytes);
      await writeFile(join(copy, 'copy.png'), bytes);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await clearNativeSourceSearchChoices();
      await browser.tauri.execute(
        async ({ core }, paths) => {
          const token = await core.invoke('library_e2e_grant_folders', { paths });
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
          if (typeof choose !== 'function') throw new Error('Missing folder picker control');
          Reflect.apply(choose, bridge, [token]);
        },
        [parent, child, copy],
      );
      await $('[data-testid="library-add-folder"]').click();
      await browser.waitUntil(async () => {
        const list = await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources'));
        if (!Array.isArray(list) || list.length !== 3) return false;
        roots = list.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
        return true;
      });
      // Registry admission precedes scans and the home batch's final aggregate activation.
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      await $(`[data-testid="library-source-${roots[0]}"]`).click();
      await expect($(`[data-testid="library-source-${roots[0]}"]`)).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('0');
      await toggleSourceScanScope(false);
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await $('[data-testid="library-all-sources"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      const before = decodeSourceQueryView(
        await browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
          if (typeof read !== 'function' || typeof context !== 'function')
            throw new Error('Missing aggregate view');
          return { assets: Reflect.apply(read, bridge, []), query: Reflect.apply(context, bridge, []) };
        }),
      );
      const readOriginalQuery = async () =>
        Schema.decodeUnknownSync(SourceQueryPageSchema)(
          await browser.tauri.execute(async ({ core }, queryId) => {
            const query = await core.invoke('library_read_source_query', { queryId });
            return core.invoke('library_browse_source_query', {
              payload: {
                queryId,
                expectedRevision: Reflect.get(query ?? {}, 'revision'),
                filter: { minimumRating: null, favoriteOnly: false, label: null },
                sort: { field: 'name', direction: 'asc' },
                offset: 0,
                limit: 20,
              },
            });
          }, before.query.queryId),
        );
      const originalIds = before.assets.map((asset) => asset.displayItemId).toSorted();
      await $(`[data-testid="library-source-${roots[1]}"]`).click();
      // Parent and child both have one image: the count alone cannot fence source switching.
      await expect($(`[data-testid="library-source-${roots[1]}"]`)).toHaveAttribute('aria-current', 'page');
      await browser.waitUntil(async () =>
        browser.execute((expectedRoot) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          const assets = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
          return (
            Array.isArray(assets) &&
            assets.length === 1 &&
            Reflect.get(assets[0] ?? {}, 'rootId') === expectedRoot
          );
        }, roots[1]),
      );
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const select = Reflect.get(bridge ?? {}, 'selectLocation');
        if (typeof read !== 'function' || typeof select !== 'function')
          throw new Error('Missing root selection');
        const assets = Reflect.apply(read, bridge, []);
        if (!Array.isArray(assets) || assets.length !== 1) throw new Error('Incomplete root fixture');
        Reflect.apply(select, bridge, [Reflect.get(assets[0] ?? {}, 'locationKey')]);
      });
      await $('[data-testid="command-palette-trigger"]').click();
      await $('[data-testid="command-palette-input"]').setValue('Renommer');
      await $('[data-testid="command-rename-selection"]').click();
      await $('[data-testid="rename-template"]').setValue('after.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(1);
      // A rescan must not repair the aliases before these assertions exercise catalogue commit.
      await browser.tauri.execute(async ({ core }, ids) => {
        await Promise.all(
          ids.map((rootId: string) => core.invoke('library_e2e_stop_source_watch', { rootId })),
        );
      }, roots);
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-complete"]').waitForDisplayed();
      await assertNativeQueryRenameNamespace(before.query.queryId, roots[1]!);
      const after = await readOriginalQuery();
      expect(after.total).toBe(2);
      expect(after.items.map((item) => item.itemId).toSorted()).toEqual(originalIds);
      expect(after.items.find((item) => item.asset.rootId === roots[0])?.asset.fileName).toBe('after.png');
      expect((await readFile(join(child, 'after.png'))).equals(bytes)).toBe(true);
      expect((await readFile(join(copy, 'copy.png'))).equals(bytes)).toBe(true);
      await $('[data-testid="rename-undo-preview"]').click();
      await $('[data-testid="rename-undo-confirm"]').click();
      await $('[data-testid="rename-undo-complete"]').waitForDisplayed();
      const undone = await readOriginalQuery();
      expect(undone.items.map((item) => item.itemId).toSorted()).toEqual(originalIds);
      expect(undone.items.find((item) => item.asset.rootId === roots[0])?.asset.fileName).toBe('before.png');
      expect((await readFile(join(child, 'before.png'))).equals(bytes)).toBe(true);
      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="library-all-sources"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      // Reopen the same backing root from the aggregate, which deliberately displays no root.
      await $(`[data-testid="library-source-${roots[1]}"]`).click();
      await expect($(`[data-testid="library-source-${roots[1]}"]`)).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('1');
    } finally {
      if (roots.length)
        await browser.tauri.execute(async ({ core }, ids) => {
          await Promise.all(
            ids.map((rootId: string) => core.invoke('library_remove_chosen_source', { rootId })),
          );
        }, roots);
      await browser.execute(() => localStorage.removeItem('infinite-viewer.source-query-resume.v1'));
      await rm(directory, { recursive: true, force: true });
    }
  });
});
