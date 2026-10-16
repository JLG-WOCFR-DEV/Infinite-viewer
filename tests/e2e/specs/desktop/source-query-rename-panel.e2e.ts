import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, readdir, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';

async function openRename(): Promise<void> {
  await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
    const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
    if (typeof read !== 'function' || typeof select !== 'function')
      throw new Error('Missing query selection');
    const rows = Reflect.apply(read, bridge, []);
    if (!Array.isArray(rows) || rows.length !== 2) throw new Error('Expected two native query images');
    Reflect.apply(select, bridge, [rows.map((row) => Reflect.get(row ?? {}, 'displayItemId'))]);
  });
  await $('[data-testid="command-palette-trigger"]').click();
  await $('[data-testid="command-palette-input"]').setValue('Renommer');
  await $('[data-testid="command-rename-selection"]').click();
  await $('[data-testid="rename-panel"]').waitForDisplayed();
}

describe('native aggregate rename panel', () => {
  it('retires an obsolete startup signet, renames two folders, undoes and resumes after source removal', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-query-rename-panel-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    let roots: string[] = [];
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(
        paths.map(async (path) => {
          await mkdir(path);
          await writeFile(join(path, 'before.png'), bytes);
        }),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await browser.execute(() => {
        localStorage.setItem(
          'infinite-viewer.source-query-resume.v1',
          JSON.stringify({
            version: 1,
            queryId: crypto.randomUUID(),
            filter: { minimumRating: null, favoriteOnly: false, label: null },
            sort: { field: 'name', direction: 'asc' },
            activeItemId: null,
            activeIndex: null,
            pageOffset: 0,
            layout: 'grid',
          }),
        );
      });
      await browser.refresh();
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await $('[data-empty-kind="home"]').waitForDisplayed();
      await browser.waitUntil(
        () => browser.execute(() => localStorage.getItem('infinite-viewer.source-query-resume.v1') === null),
        { timeoutMsg: 'The obsolete source signet was retained' },
      );
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }, folders) => {
        const grant = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing native picker bridge');
        Reflect.apply(choose, bridge, [grant]);
      }, paths);
      await $('[data-testid="library-add-folder"]').click();
      await browser.waitUntil(
        () =>
          browser.execute(() => {
            const bridge = Reflect.get(window, 'infiniteViewerE2E');
            const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
            if (typeof read !== 'function') return false;
            const rows = Reflect.apply(read, bridge, []);
            return (
              Array.isArray(rows) &&
              rows.length === 2 &&
              rows.every((row) => Reflect.get(row ?? {}, 'displayItemId'))
            );
          }),
        { timeout: 30_000, timeoutMsg: 'The two native source images did not reach the aggregate view' },
      );
      const list = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_list_chosen_sources'),
      );
      if (!Array.isArray(list)) throw new Error('Missing chosen native sources');
      roots = list.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
      expect(roots).toHaveLength(2);
      await browser.tauri.execute(
        async ({ core }, ids) =>
          Promise.all(ids.map((rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }))),
        roots,
      );
      await openRename();
      await $('[data-testid="rename-template"]').setValue('after-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
      expect(await readdir(paths[0]!)).toEqual(['before.png']);
      expect(await readdir(paths[1]!)).toEqual(['before.png']);
      await $('[data-testid="rename-confirm"]').click();
      await expect($('[data-testid="rename-complete"]')).toHaveText('2 fichiers renommés');
      for (const path of paths) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Inspect each actual source after the same completed confirmation.
        const files = await readdir(path);
        expect(files).toHaveLength(1);
        expect(files[0]).toMatch(/^after-0[12]\.png$/u);
        // oxlint-disable-next-line eslint/no-await-in-loop -- Verify byte preservation in each source independently.
        expect((await readFile(join(path, files[0]!))).equals(bytes)).toBe(true);
      }
      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="rename-history-undo"]').click();
      await expect($('[data-testid="rename-report-count"]')).toHaveText('2');
      await $('[data-testid="rename-undo-preview"]').click();
      await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
      await $('[data-testid="rename-undo-confirm"]').click();
      await expect($('[data-testid="rename-undo-complete"]')).toHaveText('2 noms d’origine rétablis');
      expect(await readdir(paths[0]!)).toEqual(['before.png']);
      expect(await readdir(paths[1]!)).toEqual(['before.png']);
      await $('[data-testid="rename-close"]').click();
      await openRename();
      await $('[data-testid="rename-template"]').setValue('resumed-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await expect($('[data-testid="rename-error"]')).toHaveText(expect.stringContaining('Réessayez'));
      await $('[data-testid="rename-close"]').waitForEnabled();
      await $('[data-testid="rename-close"]').click();
      await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_remove_chosen_source', { rootId }),
        roots[1]!,
      );
      await $('[data-testid="rename-history-resume"]').click();
      await expect($('[data-testid="rename-report-count"]')).toHaveText('2');
      await $('[data-testid="rename-resume-confirm"]').click();
      await expect($('[data-testid="rename-resume-complete"]')).toHaveText('Renommage terminé');
      for (const path of paths) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Recovery must publish both persisted source entries, including the removed source.
        const files = await readdir(path);
        expect(files).toHaveLength(1);
        expect(files[0]).toMatch(/^resumed-0[12]\.png$/u);
        // oxlint-disable-next-line eslint/no-await-in-loop -- Verify the original bytes also survived interrupted recovery.
        expect((await readFile(join(path, files[0]!))).equals(bytes)).toBe(true);
      }
      await $('[data-testid="rename-close"]').click();
    } finally {
      if (roots.length)
        await browser.tauri.execute(
          async ({ core }, ids) =>
            Promise.all(
              ids.map(async (rootId) => {
                await core.invoke('library_e2e_stop_source_watch', { rootId });
                await core.invoke('library_remove_chosen_source', { rootId });
              }),
            ),
          roots,
        );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
