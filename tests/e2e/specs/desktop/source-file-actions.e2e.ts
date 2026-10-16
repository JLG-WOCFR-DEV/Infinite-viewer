import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { exerciseSourceFileActions } from '../../source-file-action-support';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native aggregate file actions', () => {
  it('trashes and restores a real selected location without losing the other files or query identities', async function () {
    this.timeout(300_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-file-actions-'));
    const paths = ['first', 'second', 'third'].map((name) => join(directory, name));
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(
        paths.map(async (path, index) => {
          await mkdir(path);
          await writeFile(join(path, `image${index}.png`), bytes);
        }),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }) => {
        const sources = await core.invoke('library_list_chosen_sources');
        if (!Array.isArray(sources)) throw new Error('Missing sources');
        for (const row of sources)
          // oxlint-disable-next-line eslint/no-await-in-loop -- Remove each source before admitting the next fixture batch.
          await core.invoke('library_remove_chosen_source', { rootId: Reflect.get(row ?? {}, 'rootId') });
      });
      const grant = await browser.tauri.execute(
        ({ core }, folders) => core.invoke('library_e2e_grant_folders', { paths: folders }),
        paths,
      );
      await browser.execute((token) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing picker control');
        Reflect.apply(choose, bridge, [token]);
      }, grant);
      await $('[data-testid="library-add-folder"]').click();
      await $('[data-testid="library-all-sources"]').waitForEnabled();
      await $('[data-testid="library-all-sources"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('3');
      const result = await exerciseSourceFileActions();
      expect(result.restored.assets.map((row) => row.assetId)).toEqual(
        result.before.assets.map((row) => row.assetId),
      );
      const contents = await Promise.all(
        paths.map((path, index) => readFile(join(path, `image${index}.png`))),
      );
      expect(contents.every((value) => value.equals(bytes))).toBe(true);
      await browser.tauri.execute(async ({ core }, roots) => {
        for (const rootId of roots) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Preserve source removal ordering during cleanup.
          await core.invoke('library_remove_chosen_source', { rootId });
        }
      }, result.before.query.sourceIds);
    } finally {
      await browser.execute(() => localStorage.removeItem('infinite-viewer.source-query-resume.v1'));
      await rm(directory, { recursive: true, force: true });
    }
  });
});
