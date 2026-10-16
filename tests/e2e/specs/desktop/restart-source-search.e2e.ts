import { expect } from '@wdio/globals';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { Schema } from 'effect';
import { SourceQueryResumeSchema } from '@infinite-viewer/contracts';
import { showBalancedChrome, expandBrowseFilters } from '../../viewer-ui-support';
import {
  exerciseSourceSearchReturn,
  clearNativeSourceSearchChoices,
  openNativeSourceSearchFixture,
} from '../../source-search-support';

const phase = process.env['INFINITE_VIEWER_RESTART_PHASE'];
const directory = process.env['INFINITE_VIEWER_RESTART_LIBRARY'];
const statePath = process.env['INFINITE_VIEWER_RESTART_STATE'];
if ((phase !== 'seed' && phase !== 'verify') || !directory || !statePath)
  throw new Error('Source search restart requires an isolated two-process fixture');
const key = 'infinite-viewer.source-query-resume.v1';
const decode = Schema.decodeUnknownSync(SourceQueryResumeSchema);
async function bookmark() {
  const raw = await browser.execute((name) => localStorage.getItem(name), key);
  if (!raw) throw new Error('Missing persisted source search bookmark');
  return decode(JSON.parse(raw));
}

describe(`source search restart (${phase})`, () => {
  it('preserves the temporary Photo context and original filtered selection across native processes', async function () {
    this.timeout(120_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    const processId = Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
    if (phase === 'seed') {
      const names = ['Alpha', 'Beta', 'Gamma'];
      const folders = names.map((name) => join(directory, name));
      const bytes = await Promise.all(
        ['01-horizon.png', '02-portrait.png', '03-grid.png'].map((name) =>
          readFile(
            resolve(import.meta.dirname, '../../../../apps/desktop/src-tauri/resources/sample-library', name),
          ),
        ),
      );
      await Promise.all(folders.map((path) => mkdir(path)));
      await Promise.all(
        folders.map((path, index) => writeFile(join(path, `${names[index]}.png`), bytes[index]!)),
      );
      await showBalancedChrome();
      await clearNativeSourceSearchChoices();
      await browser.tauri.execute(async ({ core }, paths) => {
        const token = await core.invoke('library_e2e_grant_folders', { paths });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing source picker');
        Reflect.apply(choose, bridge, [token]);
      }, folders);
      await $('[data-testid="library-add-folder"]').click();
      await openNativeSourceSearchFixture();
      await exerciseSourceSearchReturn(false);
      await browser.waitUntil(async () => {
        const saved = await bookmark();
        return (
          saved.layout === 'focus' &&
          saved.activeIndex === 2 &&
          saved.returnView?.filter.favoriteOnly === true
        );
      });
      await writeFile(statePath, JSON.stringify({ processId, bookmark: await bookmark() }));
    } else {
      const raw: unknown = JSON.parse(await readFile(statePath, 'utf8'));
      const saved = decode(Reflect.get(raw ?? {}, 'bookmark'));
      expect(processId).not.toBe(Reflect.get(raw ?? {}, 'processId'));
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await expect($('[data-testid="inspector-name"]')).toHaveText('Gamma.png');
      await browser.waitUntil(async () => (await bookmark()).activeItemId === saved.activeItemId);
      expect((await bookmark()).returnView).toEqual(saved.returnView);
      await $('[data-testid="photo-return"]').click();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await expandBrowseFilters();
      await expect($('[data-testid="filter-favorite"]')).toHaveAttribute('aria-pressed', 'true');
      await expect($('[data-testid="inspector-name"]')).toHaveText('Alpha.png');
      await browser.waitUntil(async () => (await bookmark()).returnView === undefined);
      expect((await bookmark()).queryId).toBe(saved.queryId);
      expect((await bookmark()).activeItemId).toBe(saved.returnView!.activeItemId);
    }
  });
});
