import { BrowsePageSchema, ChosenSourcesSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { chmod, mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { showBalancedChrome } from '../../viewer-ui-support';

async function readView() {
  return decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      if (typeof read !== 'function' || typeof context !== 'function')
        throw new Error('Missing source query');
      return { assets: Reflect.apply(read, bridge, []), query: Reflect.apply(context, bridge, []) };
    }),
  );
}

async function addFolders(paths: string[]) {
  const grant = await browser.tauri.execute(
    ({ core }, folders) => core.invoke('library_e2e_grant_folders', { paths: folders }),
    paths,
  );
  await browser.execute((token) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
    if (typeof choose !== 'function') throw new Error('Missing native picker control');
    Reflect.apply(choose, bridge, [token]);
  }, grant);
  await $('[data-testid="library-add-folder"]').click();
  await $('[data-testid="library-add-folder"]').waitForEnabled();
}

async function rescan(rootId: string) {
  return browser.tauri.execute(async ({ core }, id) => {
    // OS and overflow-fixture revisions are independent; observe the real publication event.
    const event = 'library://watch-rescanned';
    const internals = Reflect.get(window, '__TAURI_INTERNALS__');
    const transform = Reflect.get(internals ?? {}, 'transformCallback');
    const unregister = Reflect.get(internals ?? {}, 'unregisterCallback');
    if (typeof transform !== 'function' || typeof unregister !== 'function')
      throw new Error('Missing native event callbacks');
    let received: ((value: unknown) => void) | undefined;
    const published = new Promise<unknown>((resolveEvent) => {
      received = resolveEvent;
    });
    const handler = Reflect.apply(transform, internals, [
      (raw: unknown) => {
        const payload = Reflect.get(raw ?? {}, 'payload');
        if (Reflect.get(payload ?? {}, 'rootId') === id) received?.(payload);
      },
    ]);
    const eventId = await core.invoke('plugin:event|listen', { event, target: { kind: 'Any' }, handler });
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await core.invoke('library_e2e_inject_watch_overflow', { rootId: id });
      return await Promise.race([
        published,
        new Promise<never>((_, reject) => {
          timer = setTimeout(
            () => reject(new Error('Registered source watcher did not publish its rescan')),
            10_000,
          );
        }),
      ]);
    } finally {
      clearTimeout(timer);
      const events = Reflect.get(window, '__TAURI_EVENT_PLUGIN_INTERNALS__');
      const remove = Reflect.get(events ?? {}, 'unregisterListener');
      if (typeof remove === 'function') Reflect.apply(remove, events, [event, eventId]);
      await core.invoke('plugin:event|unlisten', { event, eventId });
      Reflect.apply(unregister, internals, [handler]);
    }
  }, rootId);
}

describe('native chosen-source availability', function () {
  this.timeout(120_000);
  it('preserves edits and selection through disappearance, replacement, denied access, recovery and explicit relocation', async () => {
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-availability-'));
    const first = join(directory, 'first');
    const second = join(directory, 'second');
    const parked = join(directory, 'parked');
    const relocated = join(directory, 'relocated');
    let roots: string[] = [];
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(
        [first, second].map(async (path, index) => {
          await mkdir(path);
          await writeFile(join(path, `image${index}.png`), bytes);
        }),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }) => {
        const chosen = await core.invoke('library_list_chosen_sources');
        if (!Array.isArray(chosen)) throw new Error('Missing source list');
        for (const source of chosen)
          // oxlint-disable-next-line eslint/no-await-in-loop -- Source removal is ordered before fixture admission.
          await core.invoke('library_remove_chosen_source', { rootId: Reflect.get(source ?? {}, 'rootId') });
      });
      await addFolders([first, second]);
      await $('[data-testid="library-all-sources"]').waitForEnabled();
      await $('[data-testid="library-all-sources"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      const initial = await readView();
      roots = [...initial.query.sourceIds];
      const target = initial.assets.find((row) => row.fileName === 'image0.png');
      const other = initial.assets.find((row) => row.fileName === 'image1.png');
      if (!target || !other) throw new Error('Missing admitted images');
      const rect = [12, 24, 320, 180];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_update_classification', {
            payload: { assetId: payload.assetId, rating: 5, favorite: true, label: 'yellow' },
          });
          await core.invoke('library_set_asset_note', {
            payload: { assetId: payload.assetId, note: 'Preserve me' },
          });
          await core.invoke('library_set_canvas_position', {
            payload: { rootId: payload.rootId, locationKey: payload.locationKey, rect: payload.rect },
          });
        },
        { ...target, rect },
      );
      await $('[data-testid="browse-sort-name"]').click();
      await $('[data-testid="browse-sort-name"]').click();
      await browser.waitUntil(async () =>
        (await readView()).assets.some((row) => row.assetId === target.assetId && row.rating === 5),
      );
      await browser.execute(
        (itemIds) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
          if (typeof select !== 'function') throw new Error('Missing full selection control');
          Reflect.apply(select, bridge, [itemIds]);
        },
        initial.assets.map((row) => row.displayItemId),
      );
      const selection = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getSelection');
        if (typeof read !== 'function') throw new Error('Missing selection snapshot');
        return Reflect.apply(read, bridge, []);
      });
      const source = $(`[data-testid="library-source-${target.rootId}"]`);
      const otherSource = $(`[data-testid="library-source-${other.rootId}"]`);
      const assertPreserved = async () => {
        const current = await readView();
        expect(current.query.queryId).toBe(initial.query.queryId);
        expect(current.query.sourceIds).toEqual(initial.query.sourceIds);
        expect(current.assets.map((row) => [row.displayItemId, row.assetId, row.locationKey])).toEqual(
          initial.assets.map((row) => [row.displayItemId, row.assetId, row.locationKey]),
        );
        expect(current.assets.find((row) => row.assetId === target.assetId)).toMatchObject({
          rating: 5,
          favorite: true,
          label: 'yellow',
        });
        const retained = await browser.tauri.execute(
          async ({ core }, payload) => ({
            page: await core.invoke('library_browse_page', { rootId: payload.rootId, offset: 0, limit: 10 }),
            note: await core.invoke('library_read_asset_note', { assetId: payload.assetId }),
          }),
          target,
        );
        const page = Schema.decodeUnknownSync(BrowsePageSchema)(retained.page);
        expect(page.total).toBe(1);
        expect(page.assets[0]).toMatchObject({
          assetId: target.assetId,
          locationKey: target.locationKey,
          rating: 5,
          favorite: true,
          label: 'yellow',
          canvasRect: rect,
          missing: false,
        });
        expect(Reflect.get(retained.note ?? {}, 'note')).toBe('Preserve me');
        expect(
          await browser.execute(() => {
            const bridge = Reflect.get(window, 'infiniteViewerE2E');
            const read = Reflect.get(bridge ?? {}, 'getSelection');
            if (typeof read !== 'function') throw new Error('Missing selection snapshot');
            return Reflect.apply(read, bridge, []);
          }),
        ).toEqual(selection);
        await expect(otherSource).toBeEnabled();
      };

      await rename(first, parked);
      expect(Reflect.get((await rescan(target.rootId)) ?? {}, 'error')).toEqual(expect.any(String));
      await expect(source).toBeDisabled();
      await expect(source).toHaveText(expect.stringContaining('Indisponible'));
      await assertPreserved();

      await mkdir(first);
      await writeFile(join(first, 'image0.png'), bytes);
      expect(Reflect.get((await rescan(target.rootId)) ?? {}, 'error')).toEqual(expect.any(String));
      await $('[data-testid="source-list-retry"]').click();
      await expect(source).toBeDisabled();
      const rejected = await browser.tauri.execute(async ({ core }, payload) => {
        try {
          await core.invoke('photo_move_to_trash', {
            payload: { assetId: payload.assetId, locationKey: payload.locationKey },
          });
          return false;
        } catch {
          return true;
        }
      }, target);
      expect(rejected).toBe(true);
      expect((await readFile(join(first, 'image0.png'))).equals(bytes)).toBe(true);
      await assertPreserved();

      await rm(first, { recursive: true });
      await rename(parked, first);
      await $('[data-testid="source-list-retry"]').click();
      await expect(source).toBeEnabled();
      await expect($('[data-testid="source-list-retry"]')).not.toExist();
      await assertPreserved();

      if (process.platform !== 'win32') {
        await chmod(first, 0o000);
        const denied = await rescan(target.rootId);
        await expect(source).toBeDisabled();
        if (Reflect.get(denied ?? {}, 'error') === null) {
          expect(Reflect.get(denied ?? {}, 'removedLocationCount')).toBe(0);
          expect(Reflect.get(denied ?? {}, 'catalogTotal')).toBe(1);
        }
        await assertPreserved();
        await chmod(first, 0o700);
        await browser.execute(() => window.dispatchEvent(new Event('focus')));
        await expect(source).toBeEnabled();
        await assertPreserved();
      }

      await rename(first, relocated);
      await rescan(target.rootId);
      await expect(source).toBeDisabled();
      await addFolders([relocated]);
      await expect(source).toBeEnabled();
      const chosen = Schema.decodeUnknownSync(ChosenSourcesSchema)(
        await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources')),
      );
      expect(chosen.map((row) => row.rootId)).toEqual(roots);
      await assertPreserved();
      expect((await readFile(join(relocated, 'image0.png'))).equals(bytes)).toBe(true);
    } finally {
      await chmod(first, 0o700).catch(() => undefined);
      for (const rootId of roots)
        // oxlint-disable-next-line eslint/no-await-in-loop -- Stop each owned watcher before deleting the fixture folders.
        await browser.tauri.execute(
          ({ core }, id) => core.invoke('library_remove_chosen_source', { rootId: id }),
          rootId,
        );
      await browser.execute(() => localStorage.removeItem('infinite-viewer.source-query-resume.v1'));
      await rm(directory, { recursive: true, force: true });
    }
  });
});
