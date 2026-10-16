import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';
import {
  exerciseSourceSearchReturn,
  clearNativeSourceSearchChoices,
  openNativeSourceSearchFixture,
} from '../../source-search-support';
import { SourceQuerySchema, SourceQuerySearchPageSchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';

describe('native aggregate source search', () => {
  it('searches real separate sources and restores the filtered grid after Photo navigation', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-search-'));
    const names = ['Alpha', 'Beta', 'Gamma'];
    const originals = await Promise.all(
      ['01-horizon.png', '02-portrait.png', '03-grid.png'].map((name) =>
        readFile(
          resolve(import.meta.dirname, '../../../../apps/desktop/src-tauri/resources/sample-library', name),
        ),
      ),
    );
    const folders = names.map((name) => join(directory, name));
    let roots: string[] = [];
    try {
      await Promise.all(folders.map((folder) => mkdir(folder)));
      await Promise.all(
        folders.map((folder, index) => writeFile(join(folder, `${names[index]}.png`), originals[index]!)),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await clearNativeSourceSearchChoices();
      await browser.tauri.execute(async ({ core }, paths) => {
        const token = await core.invoke('library_e2e_grant_folders', { paths });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing source folder picker');
        Reflect.apply(choose, bridge, [token]);
      }, folders);
      await $('[data-testid="library-add-folder"]').click();
      roots = await openNativeSourceSearchFixture();
      await exerciseSourceSearchReturn();
      const query = Schema.decodeUnknownSync(SourceQuerySchema)(
        await browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
          if (typeof read !== 'function') throw new Error('Missing accepted source query');
          return Reflect.apply(read, bridge, []);
        }),
      );
      roots = [...query.sourceIds];
      const result = Schema.decodeUnknownSync(SourceQuerySearchPageSchema)(
        await browser.tauri.execute(
          ({ core }, payload) => core.invoke('library_search_source_query', { payload }),
          {
            queryId: query.queryId,
            expectedRevision: query.revision,
            query: 'Gamma',
            filter: { minimumRating: null, favoriteOnly: false, label: null },
            sort: { field: 'name', direction: 'asc' },
            offset: 0,
            limit: 40,
          },
        ),
      );
      expect(result.total).toBe(1);
      expect(result.contextTotal).toBe(3);
      expect(result.items[0]!.asset.layoutIndex).toBe(2);
      expect(result.items[0]!.asset.rootId).not.toBe(query.queryId);
      expect(JSON.stringify(result)).not.toContain(directory);
      const retained = await Promise.all(
        folders.map((folder, index) => readFile(join(folder, `${names[index]}.png`))),
      );
      expect(retained.every((bytes, index) => bytes.equals(originals[index]!))).toBe(true);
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
