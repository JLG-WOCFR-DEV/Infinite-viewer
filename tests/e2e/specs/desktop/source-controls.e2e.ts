import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native source management controls', () => {
  it('adds two real folders through the chrome and retires the active view without deleting originals', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-controls-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    let roots: string[] = [];
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(paths.map((path) => mkdir(path)));
      await Promise.all(paths.map((path) => writeFile(join(path, 'original.png'), bytes)));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      const grant = await browser.tauri.execute(async ({ core }, folders) => {
        const id = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing opaque picker bridge');
        Reflect.apply(choose, bridge, [id]);
        return id;
      }, paths);
      expect(typeof grant).toBe('string');
      await $('[data-testid="library-add-folder"]').click();
      await browser.waitUntil(
        async () => {
          const list = await browser.tauri.execute(async ({ core }) =>
            core.invoke('library_list_chosen_sources'),
          );
          if (!Array.isArray(list) || list.length !== 2) return false;
          roots = list.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
          return true;
        },
        { timeout: 30_000, timeoutMsg: 'Native picker batch did not publish both chosen sources' },
      );
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      await $(`[data-testid="library-source-${roots[0]}"]`).click();
      await expect($(`[data-testid="library-source-${roots[0]}"]`)).toHaveAttribute('aria-current', 'page');
      await expect($(`[data-testid="library-source-${roots[1]}"]`)).toBeDisplayed();
      await browser.waitUntil(
        async () => {
          const grid = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_grid_snapshot'));
          return Reflect.get(grid ?? {}, 'total') === 1;
        },
        { timeout: 30_000, timeoutMsg: 'The active root was not installed in the native viewport' },
      );
      await $('[data-testid="source-scan-options"]').click();
      const remove = $(`[data-testid="source-remove-${roots[0]}"]`);
      await remove.waitForDisplayed();
      await remove.click();
      await $(`[data-testid="library-source-${roots[0]}"]`).waitForExist({ reverse: true });
      await expect($('[data-empty-kind="home"]')).toBeDisplayed();
      await browser.waitUntil(
        async () => {
          const grid = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_grid_snapshot'));
          return (
            Reflect.get(grid ?? {}, 'total') === 0 &&
            Array.isArray(Reflect.get(grid ?? {}, 'items')) &&
            Reflect.get(grid ?? {}, 'items').length === 0
          );
        },
        { timeout: 10_000, timeoutMsg: 'The retired root left native layout items behind' },
      );
      const remaining = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_list_chosen_sources'),
      );
      expect(
        Array.isArray(remaining) ? remaining.map((source) => Reflect.get(source ?? {}, 'rootId')) : [],
      ).toEqual([roots[1]]);
      expect((await readFile(join(paths[0]!, 'original.png'))).equals(bytes)).toBe(true);
      expect((await readFile(join(paths[1]!, 'original.png'))).equals(bytes)).toBe(true);
    } finally {
      if (roots.length)
        await browser.tauri.execute(
          async ({ core }, ids) =>
            Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
          roots,
        );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
