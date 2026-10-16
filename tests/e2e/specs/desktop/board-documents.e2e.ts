import { ViewportReplayResultSchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';
async function settled(count: number) {
  let last: unknown;
  try {
    await browser.waitUntil(
      async () => {
        const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
        last = state;
        return (
          Reflect.get(state ?? {}, 'loading') === false &&
          Reflect.get(state ?? {}, 'animating') === false &&
          Reflect.get(state ?? {}, 'residentImages') === count &&
          Reflect.get(state ?? {}, 'error') === false
        );
      },
      { timeout: 15_000, interval: 50, timeoutMsg: 'Document UI did not reach the native spatial scene' },
    );
  } catch (cause) {
    throw new Error(`Document UI expected ${count} residents: ${JSON.stringify(last)}`, { cause });
  }
}
describe('native moodboard document UI', () => {
  it('composes two real sources, undoes, saves its view, switches documents and reopens', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-board-ui-'));
    const folders = [join(directory, 'first'), join(directory, 'second')];
    const documents: string[] = [];
    let roots: string[] = [];
    try {
      await Promise.all(folders.map((folder) => mkdir(folder)));
      const resources = resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library',
      );
      const files = await readFile(join(resources, '01-horizon.png'));
      // Give the second source a different real sample so aggregate de-duplication is exercised normally.
      const second = await readFile(join(resources, '02-portrait.png'));
      await Promise.all([
        writeFile(join(folders[0]!, 'first.png'), files),
        writeFile(join(folders[1]!, 'second.png'), second),
      ]);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        folders,
      );
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      const chosen = await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources'));
      if (!Array.isArray(chosen)) throw new Error('Missing chosen sources');
      roots = chosen.map((row) => String(Reflect.get(row ?? {}, 'rootId')));
      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('Références');
      await $('[data-testid="board-save-name"]').click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      await settled(0);
      const firstButton = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
      if (!firstButton) throw new Error('Missing created document');
      const firstId = firstButton.slice('board-open-'.length);
      documents.push(firstId);
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      const addSource = async (rootId: string, expectedCount: number) => {
        await $(`[data-testid="library-source-${rootId}"]`).click();
        await expect($('[data-testid="library-total"]')).toHaveText('1');
        await browser.waitUntil(
          () =>
            browser.execute((root) => {
              const bridge = Reflect.get(window, 'infiniteViewerE2E');
              const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
              if (typeof get !== 'function') return false;
              const assets: unknown = Reflect.apply(get, bridge, []);
              return (
                Array.isArray(assets) &&
                assets.length === 1 &&
                Reflect.get(assets[0] ?? {}, 'rootId') === root
              );
            }, rootId),
          { timeout: 10_000, timeoutMsg: 'The requested source was not loaded before appending' },
        );
        await browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
          if (typeof get !== 'function' || typeof select !== 'function')
            throw new Error('Missing source selection fixture');
          const rows: unknown = Reflect.apply(get, bridge, []);
          if (!Array.isArray(rows) || rows.length !== 1) throw new Error('Missing real source image');
          Reflect.apply(select, bridge, [rows.map((row) => Reflect.get(row ?? {}, 'locationKey'))]);
        });
        await $(`[data-testid="board-add-${firstId}"]`).waitForEnabled();
        await $(`[data-testid="board-add-${firstId}"]`).click();
        await expect($('[data-testid="board-node-count"]')).toHaveText(`${expectedCount} éléments`);
        await settled(expectedCount);
      };
      await addSource(roots[0]!, 1);
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      await addSource(roots[1]!, 2);
      await $('[data-testid="board-undo"]').click();
      await settled(1);
      await $('[data-testid="board-redo"]').click();
      await settled(2);
      await browser.tauri.execute(async ({ core }) => {
        const state = await core.invoke('viewport_replay_input', { batch: { events: [] } });
        const center = Reflect.get(state ?? {}, 'worldCenter');
        const zoom = Reflect.get(state ?? {}, 'log2Zoom');
        if (!Array.isArray(center) || center.length !== 2 || typeof zoom !== 'number')
          throw new Error('Missing native document camera');
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing document selection surface');
        const rect = surface.getBoundingClientRect();
        // AppendAssets places the first occurrence at world (0, 0). Target its interior,
        // projected from the real camera; viewport resize can change the camera center.
        const x = rect.width / 2 + (20 - Number(center[0])) * 2 ** zoom;
        const y = rect.height / 2 + (20 - Number(center[1])) * 2 ** zoom;
        if (x < 0 || y < 0 || x > rect.width || y > rect.height)
          throw new Error('The known occurrence is outside the native viewport');
        surface.dispatchEvent(
          new MouseEvent('click', {
            bubbles: true,
            clientX: rect.left + x,
            clientY: rect.top + y,
          }),
        );
      });
      await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 1 sélectionné');
      await $('[data-testid="board-fit-selection"]').click();
      await browser.waitUntil(
        async () => {
          const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
          return Reflect.get(state ?? {}, 'animating') === false;
        },
        { timeout: 10_000 },
      );
      await browser.execute(() => {
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing document keyboard owner');
        surface.focus();
        surface.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: 'a',
            code: 'KeyA',
            metaKey: true,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
      await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 2 sélectionnés');
      await $('[data-testid="board-fit-selection"]').click();
      await settled(2);
      await $('[data-testid="board-fit"]').click();
      await settled(2);
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'scrollPan', deltaX: 120, deltaY: -40 }] },
        }),
      );
      const camera = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      const aliasRevision = await browser.tauri.execute(async ({ core }, boardId) => {
        const doc = await core.invoke('library_board_read', { boardId });
        const revision = Reflect.get(doc ?? {}, 'revision');
        await core.invoke('viewport_set_scene', {
          payload: {
            boardContext: { boardId: boardId.toUpperCase(), revision },
            totalAssets: 2,
            windowOffset: 0,
            windowLimit: 1024,
            assets: [],
          },
        });
        const after = await core.invoke('library_board_read', { boardId });
        return { before: revision, after: Reflect.get(after ?? {}, 'revision') };
      }, firstId);
      expect(aliasRevision.after).toBe(aliasRevision.before);
      await settled(2);
      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('Deuxième');
      await $('[data-testid="board-save-name"]').click();
      await settled(0);
      const secondButton = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
      if (!secondButton) throw new Error('Missing second document');
      documents.push(secondButton.slice('board-open-'.length));
      await $(`[data-testid="${firstButton}"]`).click();
      await settled(2);
      const reopened = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      expect(Schema.decodeUnknownSync(ViewportReplayResultSchema)(reopened).worldCenter).toEqual(
        Schema.decodeUnknownSync(ViewportReplayResultSchema)(camera).worldCenter,
      );
      expect(Schema.decodeUnknownSync(ViewportReplayResultSchema)(reopened).log2Zoom).toBe(
        Schema.decodeUnknownSync(ViewportReplayResultSchema)(camera).log2Zoom,
      );
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      await $(`[data-testid="${firstButton}"]`).waitForEnabled();
      await $(`[data-testid="${firstButton}"]`).click();
      await settled(2);
    } finally {
      await browser.tauri.execute(async ({ core }, ids) => {
        await core.invoke('viewport_set_scene', {
          payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
        });
        for (const boardId of ids) {
          // Sequential document cleanup preserves revision fences.
          // oxlint-disable-next-line no-await-in-loop
          const doc = await core.invoke('library_board_read', { boardId });
          // oxlint-disable-next-line no-await-in-loop
          await core.invoke('library_board_apply', {
            payload: {
              boardId,
              expectedRevision: Reflect.get(doc ?? {}, 'revision'),
              operationId: crypto.randomUUID(),
              command: { SetDeleted: { deleted: true } },
            },
          });
        }
      }, documents);
      await browser.tauri.execute(
        ({ core }, ids) =>
          Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
        roots,
      );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
