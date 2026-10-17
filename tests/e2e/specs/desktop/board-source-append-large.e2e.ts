import { BoardDocumentStatusSchema, SourceQueryPageSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { readOwnedBoardRows } from '../../board-catalog-proof';
import { cleanupRenameFixture, withRenameFixtureCleanup } from '../../rename-fixture-cleanup';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { showBalancedChrome } from '../../viewer-ui-support';

const count = 5_001;
const hexId = (id: string) => id.replaceAll('-', '').toLowerCase();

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

async function selection() {
  return Schema.decodeUnknownSync(Schema.Array(Schema.UUID))(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSelection');
      if (typeof read !== 'function') throw new Error('Missing native selection observation');
      return Reflect.get(Reflect.apply(read, bridge, []) ?? {}, 'selectedLocationKeys');
    }),
  );
}

async function status(boardId: string) {
  return Schema.decodeUnknownSync(BoardDocumentStatusSchema)(
    await browser.tauri.execute(
      ({ core }, id) => core.invoke('library_board_read', { boardId: id }),
      boardId,
    ),
  );
}

async function settled(boardId: string) {
  await browser.waitUntil(
    async () => {
      const snapshot = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      return (
        Reflect.get(snapshot ?? {}, 'boardId') === boardId &&
        Reflect.get(snapshot ?? {}, 'loading') === false &&
        Reflect.get(snapshot ?? {}, 'animating') === false &&
        Reflect.get(snapshot ?? {}, 'error') === false
      );
    },
    { timeout: 15_000, interval: 50, timeoutMsg: 'The native board scene did not settle' },
  );
}

describe('native complete aggregate selection append', function () {
  // Includes bounded creation and scanning of real files; this is not a latency benchmark.
  this.timeout(300_000);
  it('persists all 5001 selected sources in order, then preserves their identities through undo, redo and reopening', async () => {
    const directory = await mkdtemp(join(tmpdir(), 'iv-board-source-append-'));
    const folders = ['first', 'second'].map((name) => join(directory, name));
    const bytes = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    );
    let sourceIds: ReadonlyArray<string> = [];
    let boardId = '';
    await withRenameFixtureCleanup(
      async () => {
        await Promise.all(folders.map((folder) => mkdir(folder)));
        for (let start = 0; start < count; start += 128) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Bound fixture writes before admitting real folders.
          await Promise.all(
            Array.from({ length: Math.min(128, count - start) }, (_, offset) => {
              const index = start + offset;
              return writeFile(
                join(folders[index % 2]!, `image-${String(index).padStart(5, '0')}.png`),
                bytes,
              );
            }),
          );
        }
        await $('[data-testid="atlas-app"]').waitForDisplayed();
        await showBalancedChrome();
        await $('[data-testid="board-create"]').click();
        await $('[data-testid="board-name"]').setValue('Sélection native complète');
        await $('[data-testid="board-save-name"]').click();
        await $('[data-testid="board-toolbar"]').waitForDisplayed();
        const openId = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
        if (!openId) throw new Error('Missing native document');
        boardId = Schema.decodeUnknownSync(Schema.UUID)(openId.slice('board-open-'.length));
        await settled(boardId);
        await $('[data-testid="board-close"]').click();
        await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
        await browser.tauri.execute(async ({ core }, paths) => {
          const grant = await core.invoke('library_e2e_grant_folders', { paths });
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
          if (typeof choose !== 'function') throw new Error('Missing native folder picker bridge');
          Reflect.apply(choose, bridge, [grant]);
        }, folders);
        await $('[data-testid="library-add-folder"]').click();
        await browser.waitUntil(
          () =>
            browser.execute((total) => {
              const bridge = Reflect.get(window, 'infiniteViewerE2E');
              const read = Reflect.get(bridge ?? {}, 'getSourceQueryOrderLength');
              return typeof read === 'function' && Reflect.apply(read, bridge, []) === total;
            }, count),
          { timeout: 120_000, timeoutMsg: 'The real aggregate did not admit all fixture locations' },
        );
        const initial = await view();
        sourceIds = initial.query.sourceIds;
        expect(sourceIds).toHaveLength(2);
        await browser.tauri.execute(
          ({ core }, ids) =>
            Promise.all(ids.map((rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }))),
          sourceIds,
        );
        const rawPages = await browser.tauri.execute(async ({ core }, query) => {
          const read = (offset: number, limit: number) =>
            core.invoke('library_browse_source_query', {
              payload: {
                queryId: query.queryId,
                expectedRevision: query.revision,
                offset,
                limit,
                filter: { minimumRating: null, favoriteOnly: false, label: null },
                sort: { field: 'name', direction: 'asc' },
              },
            });
          return Promise.all([read(0, 5_000), read(5_000, 1)]);
        }, initial.query);
        const pages = rawPages.map((page) => Schema.decodeUnknownSync(SourceQueryPageSchema)(page));
        for (const page of pages) {
          expect(page.queryId).toBe(initial.query.queryId);
          expect(page.revision).toBe(initial.query.revision);
          expect(page.total).toBe(count);
        }
        const items = pages.flatMap((page) => page.items);
        expect(items).toHaveLength(count);
        const selected = items.map((item) => item.itemId);
        expect(new Set(selected).size).toBe(count);
        await browser.execute((ids) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
          if (typeof select !== 'function') throw new Error('Missing complete selection');
          Reflect.apply(select, bridge, [ids]);
        }, selected);
        expect(await selection()).toEqual(selected);
        const residentCount = (await view()).assets.length;
        expect(residentCount).toBeGreaterThan(0);
        expect(residentCount).toBeLessThan(count);
        const before = await status(boardId);
        expect(before.nodeCount).toBe(0);
        await $(`[data-testid="board-add-${boardId}"]`).waitForEnabled();
        await expect($(`[data-testid="board-add-${boardId}"]`)).toHaveAttribute(
          'aria-label',
          `Ajouter ${count} images à Sélection native complète`,
        );
        await $(`[data-testid="board-add-${boardId}"]`).click();
        await expect($('[data-testid="board-node-count"]')).toHaveText(`${count} éléments`);
        await settled(boardId);
        const appended = await status(boardId);
        expect(appended.nodeCount).toBe(count);
        expect(appended.undoCount).toBe(before.undoCount + 1);
        const rows = await readOwnedBoardRows(boardId);
        expect(rows).toHaveLength(count);
        expect(new Set(rows.map((row) => row.nodeId)).size).toBe(count);
        expect(
          rows.map((row) => ({
            assetId: row.assetId,
            locationId: row.locationId,
            sourceAssetId: row.sourceAssetId,
            sourceLocationId: row.sourceLocationId,
            sourceRootId: row.sourceRootId,
            present: row.present,
          })),
        ).toEqual(
          items.map(({ asset }) => ({
            assetId: hexId(asset.assetId),
            locationId: hexId(asset.locationKey),
            sourceAssetId: hexId(asset.assetId),
            sourceLocationId: hexId(asset.locationKey),
            sourceRootId: hexId(asset.rootId),
            present: 1,
          })),
        );
        await $('[data-testid="board-undo"]').click();
        await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
        await settled(boardId);
        const undone = await status(boardId);
        expect(undone.nodeCount).toBe(0);
        expect(undone.redoCount).toBe(1);
        expect(await readOwnedBoardRows(boardId)).toEqual(rows.map((row) => ({ ...row, present: 0 })));
        await $('[data-testid="board-redo"]').click();
        await expect($('[data-testid="board-node-count"]')).toHaveText(`${count} éléments`);
        await settled(boardId);
        expect(await readOwnedBoardRows(boardId)).toEqual(rows);
        await $('[data-testid="board-close"]').click();
        await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
        expect(await selection()).toEqual(selected);
        await $(`[data-testid="${openId}"]`).click();
        await expect($('[data-testid="board-node-count"]')).toHaveText(`${count} éléments`);
        await settled(boardId);
        expect(await readOwnedBoardRows(boardId)).toEqual(rows);
        await mkdir('./artifacts/desktop', { recursive: true });
        await writeFile(
          './artifacts/desktop/board-source-append-large-proof.json',
          `${JSON.stringify(
            {
              stage: 'appended-undone-redone-reopened',
              selectedCount: selected.length,
              residentCount,
              sourceCount: sourceIds.length,
              nodeCount: rows.length,
              identityDigest: createHash('sha256').update(JSON.stringify(rows)).digest('hex'),
              selectionEntry: 'existing E2E selection bridge over actual native query identities',
              appRestartExercised: false,
              performanceBudgetQualified: false,
            },
            null,
            2,
          )}\n`,
        );
      },
      async () => {
        if (boardId) {
          await browser.tauri.execute(async ({ core }, id) => {
            await core.invoke('viewport_set_scene', {
              payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
            });
            const doc = await core.invoke('library_board_read', { boardId: id });
            await core.invoke('library_board_apply', {
              payload: {
                boardId: id,
                expectedRevision: Reflect.get(doc ?? {}, 'revision'),
                operationId: crypto.randomUUID(),
                command: { SetDeleted: { deleted: true } },
              },
            });
          }, boardId);
        }
        await cleanupRenameFixture(sourceIds, directory);
      },
    );
  });
});
