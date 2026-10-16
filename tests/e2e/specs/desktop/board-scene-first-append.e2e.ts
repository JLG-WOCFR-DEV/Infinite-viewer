import { expect } from '@wdio/globals';
import { copyFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native first append during an outgoing scene', () => {
  it('keeps the composed document when a late library scene resumes', async function () {
    this.timeout(60_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-scene-first-append-'));
    let boardId = '';
    let roots: string[] = [];
    try {
      await copyFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
        join(directory, 'fixture.png'),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(
        ({ core }, path) => core.invoke('library_e2e_drop_paths', { paths: [path] }),
        directory,
      );
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await browser.waitUntil(
        () =>
          browser.execute(() => {
            const bridge = Reflect.get(window, 'infiniteViewerE2E');
            const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
            const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
            if (typeof get !== 'function' || typeof select !== 'function') return false;
            const rows: unknown = Reflect.apply(get, bridge, []);
            if (!Array.isArray(rows) || rows.length !== 1) return false;
            Reflect.apply(select, bridge, [[Reflect.get(rows[0] ?? {}, 'locationKey')]]);
            return true;
          }),
        { timeout: 10_000, interval: 50 },
      );
      const chosen = await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources'));
      if (!Array.isArray(chosen)) throw new Error('Missing source fixture');
      roots = chosen.map((row) => String(Reflect.get(row ?? {}, 'rootId')));

      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('First append ordering fixture');
      await $('[data-testid="board-save-name"]').click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      await browser.waitUntil(
        async () => {
          const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
          boardId = String(Reflect.get(state ?? {}, 'boardId') ?? '');
          return boardId !== '' && Reflect.get(state ?? {}, 'loading') === false;
        },
        { timeout: 10_000, interval: 50 },
      );

      await browser.tauri.execute(({ core }) => core.invoke('viewport_e2e_arm_scene_pause'));
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      await browser.waitUntil(
        () =>
          browser.tauri.execute(
            async ({ core }) => (await core.invoke('viewport_e2e_scene_pause_reached')) === true,
          ),
        { timeout: 5_000, interval: 20 },
      );
      const departed = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(departed).toBeNull();
      await $(`[data-testid="board-add-${boardId}"]`).click();
      await expect($('[data-testid="board-node-count"]')).toHaveText('1 éléments');
      await browser.waitUntil(
        async () => {
          const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
          return (
            Reflect.get(state ?? {}, 'boardId') === boardId &&
            Reflect.get(state ?? {}, 'loading') === false &&
            Reflect.get(state ?? {}, 'residentImages') === 1
          );
        },
        {
          timeout: 10_000,
          interval: 50,
          timeoutMsg: 'First append did not load while the departure was held',
        },
      );
      await browser.tauri.execute(({ core }) => core.invoke('viewport_e2e_release_scene_pause'));
      await browser.waitUntil(
        () =>
          browser.tauri.execute(
            async ({ core }) => (await core.invoke('viewport_e2e_scene_pause_completed')) === true,
          ),
        { timeout: 5_000, interval: 20 },
      );
      const final = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(Reflect.get(final ?? {}, 'boardId')).toBe(boardId);
      expect(Reflect.get(final ?? {}, 'residentImages')).toBe(1);
      await expect($('[data-testid="board-toolbar"]')).toBeDisplayed();
    } finally {
      await browser.tauri.execute(
        async ({ core }, fixture) => {
          await core.invoke('viewport_e2e_release_scene_pause');
          if (fixture.boardId) {
            const doc = await core.invoke('library_board_read', { boardId: fixture.boardId });
            await core.invoke('library_board_apply', {
              payload: {
                boardId: fixture.boardId,
                expectedRevision: Reflect.get(doc ?? {}, 'revision'),
                operationId: crypto.randomUUID(),
                command: { SetDeleted: { deleted: true } },
              },
            });
          }
          await Promise.all(
            fixture.roots.map((rootId) => core.invoke('library_remove_chosen_source', { rootId })),
          );
        },
        { boardId, roots },
      );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
