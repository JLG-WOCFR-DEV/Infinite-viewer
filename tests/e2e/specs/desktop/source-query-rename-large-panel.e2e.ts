import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Schema } from 'effect';
import { SourceQueryPageSchema } from '@infinite-viewer/contracts';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { showBalancedChrome } from '../../viewer-ui-support';

const count = 5_001;
const originalName = (index: number) => `before-${String(index).padStart(4, '0')}.png`;
const targetName = (index: number) => `after-${String(index + 1).padStart(4, '0')}.png`;

async function view() {
  return decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const rows = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      if (typeof context !== 'function' || typeof rows !== 'function')
        throw new Error('Missing query bridge');
      return { query: Reflect.apply(context, bridge, []), assets: Reflect.apply(rows, bridge, []) };
    }),
  );
}

async function scrollList(kind: 'preview' | 'report'): Promise<void> {
  const geometry = await browser.execute((mode) => {
    const list = document.querySelector(`[data-testid="rename-${mode}-list"]`);
    if (!(list instanceof HTMLElement)) throw new Error('Missing rename list');
    const snapshot = {
      clientHeight: list.clientHeight,
      scrollHeight: list.scrollHeight,
      rowCount: list.querySelectorAll(`[data-testid="rename-${mode}-row"]`).length,
    };
    list.scrollTop = 2500 * 44;
    return snapshot;
  }, kind);
  expect(geometry.clientHeight).toBeGreaterThan(0);
  expect(geometry.clientHeight).toBeLessThanOrEqual(264);
  expect(geometry.scrollHeight).toBe(count * 44);
  expect(geometry.rowCount).toBeLessThanOrEqual(16);
  await $(`[data-testid="rename-${kind}-row"][aria-posinset="2501"]`).waitForDisplayed();
  await browser.execute((mode) => {
    const list = document.querySelector(`[data-testid="rename-${mode}-list"]`);
    if (!(list instanceof HTMLElement)) throw new Error('Missing rename list');
    list.scrollTop = list.scrollHeight;
  }, kind);
  const last = $(`[data-testid="rename-${kind}-row"][aria-posinset="5001"]`);
  await expect(last).toBeDisplayed();
  await expect(last).toHaveAttribute('aria-setsize', '5001');
  await expect(last).toHaveText(expect.stringContaining('after-5001.png'));
}

describe('native large aggregate rename panel', function () {
  // WDIO reads the inherited timeout before invoking the test body.
  this.timeout(300_000);
  it('scrolls and publishes all 5001 selected locations beyond the resident window and exactly undoes the batch', async function () {
    const directory = await mkdtemp(join(tmpdir(), 'iv-large-query-rename-panel-'));
    const paths = ['first', 'second'].map((name) => join(directory, name));
    // Owned 1x1 PNG fixture, identical bytes at distinct physical locations.
    const bytes = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    );
    let sourceIds: ReadonlyArray<string> = [];
    const checkFiles = async (renamed: boolean) => {
      const expected = paths.map((_, source) =>
        Array.from({ length: Math.floor((count + 1 - source) / 2) }, (_value, row) =>
          (renamed ? targetName : originalName)(row * 2 + source),
        ).toSorted(),
      );
      const actual = await Promise.all(paths.map(async (path) => (await readdir(path)).toSorted()));
      expect(actual).toEqual(expected);
      for (let start = 0; start < count; start += 128) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Bound concurrent filesystem reads while checking every original byte sequence.
        await Promise.all(
          Array.from({ length: Math.min(128, count - start) }, async (_value, offset) => {
            const index = start + offset;
            expect(
              (await readFile(join(paths[index % 2]!, (renamed ? targetName : originalName)(index)))).equals(
                bytes,
              ),
            ).toBe(true);
          }),
        );
      }
      return actual.reduce((sum, names) => sum + names.length, 0);
    };
    try {
      await Promise.all(paths.map((path) => mkdir(path)));
      for (let start = 0; start < count; start += 128) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Fixture writes are bounded and finish before native admission starts.
        await Promise.all(
          Array.from({ length: Math.min(128, count - start) }, (_value, offset) => {
            const index = start + offset;
            return writeFile(join(paths[index % 2]!, originalName(index)), bytes);
          }),
        );
      }
      await $('[data-testid="atlas-app"]').waitForDisplayed();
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
        async () => {
          const resident = (await view()).assets.length;
          return resident > 0 && resident <= 1024;
        },
        { timeout: 120_000 },
      );
      await browser.waitUntil(
        () =>
          browser.execute((total) => {
            const bridge = Reflect.get(window, 'infiniteViewerE2E');
            const read = Reflect.get(bridge ?? {}, 'getSourceQueryOrderLength');
            return typeof read === 'function' && Reflect.apply(read, bridge, []) === total;
          }, count),
        { timeout: 120_000 },
      );
      const initial = await view();
      sourceIds = initial.query.sourceIds;
      expect(sourceIds).toHaveLength(2);
      await browser.tauri.execute(
        ({ core }, ids) =>
          Promise.all(ids.map((rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }))),
        sourceIds,
      );
      const pages = await browser.tauri.execute(
        async ({ core }, request) => {
          const read = (offset: number, limit: number) =>
            core.invoke('library_browse_source_query', { payload: { ...request, offset, limit } });
          return Promise.all([read(0, 5000), read(5000, 1)]);
        },
        {
          queryId: initial.query.queryId,
          expectedRevision: initial.query.revision,
          filter: { minimumRating: null, favoriteOnly: false, label: null },
          sort: { field: 'name', direction: 'asc' },
        },
      );
      const items = pages.flatMap((page) => Schema.decodeUnknownSync(SourceQueryPageSchema)(page).items);
      expect(items).toHaveLength(count);
      const selected = items.map((item) => item.itemId);
      await browser.execute((ids) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
        if (typeof select !== 'function') throw new Error('Missing complete selection');
        Reflect.apply(select, bridge, [ids]);
      }, selected);
      const residentCount = (await view()).assets.length;
      expect(residentCount).toBeGreaterThan(0);
      expect(residentCount).toBeLessThan(count);
      await mkdir('./artifacts/desktop', { recursive: true });
      await writeFile(
        './artifacts/desktop/large-query-rename-panel-proof.json',
        JSON.stringify({
          stage: 'admitted',
          selectedCount: selected.length,
          residentCount,
          sourceCount: sourceIds.length,
        }),
      );
      await $('[data-testid="command-palette-trigger"]').click();
      await $('[data-testid="command-palette-input"]').setValue('Renommer');
      await $('[data-testid="command-rename-selection"]').click();
      await $('[data-testid="rename-panel"]').waitForDisplayed();
      await $('[data-testid="rename-template"]').setValue('after-{seq:0000}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($('[data-testid="rename-preview-count"]')).toHaveText(count.toLocaleString('fr-FR'));
      await scrollList('preview');
      await checkFiles(false);
      await $('[data-testid="rename-confirm"]').click();
      await expect($('[data-testid="rename-complete"]')).toHaveText(
        `${count.toLocaleString('fr-FR')} fichiers renommés`,
        { wait: 120_000 },
      );
      const publishedCount = await checkFiles(true);
      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="rename-history-undo"]').click();
      await expect($('[data-testid="rename-report-count"]')).toHaveText(count.toLocaleString('fr-FR'));
      await scrollList('report');
      await $('[data-testid="rename-undo-preview"]').click();
      await expect($('[data-testid="rename-preview-row"][aria-posinset="1"]')).toBeDisplayed();
      await $('[data-testid="rename-undo-confirm"]').click();
      await expect($('[data-testid="rename-undo-complete"]')).toHaveText(
        `${count.toLocaleString('fr-FR')} noms d’origine rétablis`,
        { wait: 120_000 },
      );
      const restoredCount = await checkFiles(false);
      await $('[data-testid="rename-close"]').click();
      const after = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getSelection');
        if (typeof read !== 'function') throw new Error('Missing restored selection');
        return Reflect.apply(read, bridge, []);
      });
      expect(Reflect.get(after ?? {}, 'selectedLocationKeys')).toEqual(selected);
      await writeFile(
        './artifacts/desktop/large-query-rename-panel-proof.json',
        JSON.stringify(
          {
            stage: 'completed-and-undone',
            selectedCount: selected.length,
            residentCount,
            sourceCount: sourceIds.length,
            publishedCount,
            restoredCount,
          },
          null,
          2,
        ),
      );
    } finally {
      if (sourceIds.length)
        await browser.tauri.execute(
          ({ core }, ids) =>
            Promise.all(
              ids.map(async (rootId) => {
                await core.invoke('library_e2e_stop_source_watch', { rootId });
                await core.invoke('library_remove_chosen_source', { rootId });
              }),
            ),
          sourceIds,
        );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
