import { BrowseAssetSchema, BrowsePageSchema, SourceQueryResumeSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { showBalancedChrome } from '../../viewer-ui-support';

const phase = process.env['INFINITE_VIEWER_RESTART_PHASE'];
const directory = process.env['INFINITE_VIEWER_RESTART_LIBRARY'];
const statePath = process.env['INFINITE_VIEWER_RESTART_STATE'];
const interruption = Number(process.env['INFINITE_VIEWER_TRASH_INTERRUPT_STAGE'] ?? '0');
const forceKill = process.env['INFINITE_VIEWER_TRASH_FORCE_KILL'] === '1';
if (!Number.isInteger(interruption) || interruption < 0 || interruption > 5)
  throw new Error('Invalid owned trash interruption stage');
if ((phase !== 'seed' && phase !== 'verify') || !directory || !statePath)
  throw new Error('Trash restart requires an isolated phase, library and state');
const fixtureDirectory = directory;
const paths = ['first', 'second'].map((name) => join(directory, name));
const decodeState = Schema.decodeUnknownSync(
  Schema.Struct({
    processId: Schema.Number.pipe(Schema.int(), Schema.positive()),
    bookmark: SourceQueryResumeSchema,
    target: Schema.Struct({ ...BrowseAssetSchema.fields, displayItemId: Schema.UUID }),
  }),
);
async function view() {
  return decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const query = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const assets = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      if (typeof query !== 'function' || typeof assets !== 'function') throw new Error('Missing query view');
      return { query: Reflect.apply(query, bridge, []), assets: Reflect.apply(assets, bridge, []) };
    }),
  );
}
async function command(id: 'move-to-trash' | 'undo-trash') {
  await $('[data-testid="command-palette-trigger"]').click();
  await $('[data-testid="command-palette-input"]').setValue('corbeille');
  await $(`[data-testid="command-${id}"]`).click();
  await $('[data-testid="command-palette"]').waitForDisplayed({ reverse: true });
}
async function bookmark() {
  const raw = await browser.execute(() => localStorage.getItem('infinite-viewer.source-query-resume.v1'));
  if (!raw) throw new Error('Missing persisted query bookmark');
  return Schema.decodeUnknownSync(SourceQueryResumeSchema)(JSON.parse(raw));
}

async function armInterruption() {
  await browser.tauri.execute(({ core }, options) => core.invoke('photo_e2e_arm_trash_interrupt', options), {
    stage: interruption,
    hold: forceKill,
  });
}
async function waitForInterruption() {
  await browser
    .waitUntil(
      async () =>
        (await browser.tauri.execute(({ core }) => core.invoke('photo_e2e_trash_interrupt_reached'))) ===
        interruption,
      { timeout: 90_000, timeoutMsg: `Trash operation did not reach interruption stage ${interruption}` },
    )
    .catch(async (cause: unknown) => {
      const detail = await browser.execute(() => Reflect.get(window, 'ownedTrashActionFailure'));
      const reached = await browser.tauri.execute(({ core }) =>
        core.invoke('photo_e2e_trash_interrupt_reached'),
      );
      const processId = Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
      const samplePath = join(tmpdir(), `iv-owned-trash-sample-${processId}.txt`);
      execFileSync('/usr/bin/sample', [String(processId), '1', '1', '-file', samplePath], {
        timeout: 10_000,
      });
      const frames = (await readFile(samplePath, 'utf8'))
        .split('\n')
        .filter((line) =>
          /trashItem|NSFileManager|TCC|semaphore_wait|fileSystemRepresentation|dispatch_sync|synchronous|safelock|trash_journal|fingerprint/.test(
            line,
          ),
        )
        .slice(0, 25)
        .map((line) => line.replace(/0x[0-9a-f]+/g, '<address>'));
      throw new Error(
        `${String(cause)}; native stage: ${String(reached)}; native action: ${JSON.stringify(detail)}; native frames: ${JSON.stringify(frames)}`,
      );
    });
}

async function cleanupOwnedFixture(target: { assetId: string; locationKey: string }) {
  if (process.platform === 'darwin' && (await readdir(paths[0]!)).length === 0) {
    await browser.tauri
      .execute(
        ({ core }, row) =>
          core.invoke('photo_e2e_restore_owned_trash_fixture', {
            payload: { assetId: row.assetId, locationKey: row.locationKey },
          }),
        target,
      )
      .catch((cause: unknown) => console.warn(`Owned fixture cleanup failed: ${String(cause)}`));
  }
}

describe(`durable native trash restart (${phase}, stage ${interruption}, ${forceKill ? 'SIGKILL' : 'orderly'})`, function () {
  this.timeout(180_000);
  if (phase === 'seed') {
    it('trashes a real location from the query and persists the remaining view', async () => {
      const bytes = await readFile(join(fixtureDirectory, 'restart.png'));
      const fileName = `iv-owned-restart-trash-${crypto.randomUUID()}.png`;
      await Promise.all(paths.map((path) => mkdir(path)));
      await writeFile(join(paths[0]!, fileName), bytes);
      await Promise.all(
        ['other-1.png', 'other-2.png'].map((name) => writeFile(join(paths[1]!, name), bytes)),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }, folders) => {
        const grant = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing picker bridge');
        Reflect.apply(choose, bridge, [grant]);
      }, paths);
      await $('[data-testid="library-add-folder"]').click();
      await browser.waitUntil(async () => (await view()).assets.length === 3);
      const initial = await view();
      const target = initial.assets.find((row) => row.fileName === fileName);
      if (!target) throw new Error('Missing unique owned trash target');
      await browser.tauri.execute(async ({ core }, row) => {
        await core.invoke('library_update_classification', {
          payload: { assetId: row.assetId, rating: 5, favorite: true, label: 'yellow' },
        });
        await core.invoke('library_set_asset_note', {
          payload: { assetId: row.assetId, note: 'Durable trash note' },
        });
        await core.invoke('library_set_canvas_position', {
          payload: { rootId: row.rootId, locationKey: row.locationKey, rect: [12, 24, 320, 180] },
        });
      }, target);
      await browser.execute((id) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const select = Reflect.get(bridge ?? {}, 'selectLocation');
        if (typeof select !== 'function') throw new Error('Missing query selection');
        Reflect.apply(select, bridge, [id]);
      }, target.displayItemId);
      await browser.execute(() => {
        const previous = console.warn.bind(console);
        console.warn = (...args: unknown[]) => {
          if (args[0] === 'Move to trash failed' || args[0] === 'Undo trash failed')
            Reflect.set(window, 'ownedTrashActionFailure', args.map(String));
          previous(...args);
        };
      });
      try {
        if (interruption > 0 && interruption <= 3) await armInterruption();
        await command('move-to-trash');
        if (interruption > 0 && interruption <= 3) {
          await waitForInterruption();
          expect((await readdir(paths[0]!)).length).toBe(interruption === 1 ? 1 : 0);
        } else {
          await browser.waitUntil(async () => (await view()).assets.length === 2, { timeout: 90_000 });
          expect(await readdir(paths[0]!)).toEqual([]);
          if (interruption >= 4) {
            await armInterruption();
            await command('undo-trash');
            await waitForInterruption();
            expect((await readdir(paths[0]!)).length).toBe(interruption === 5 ? 1 : 0);
          }
        }
      } catch (cause: unknown) {
        await cleanupOwnedFixture(target);
        throw cause;
      }
      const saved = await bookmark();
      expect(saved.queryId).toBe(initial.query.queryId);
      const processId = Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
      await writeFile(
        statePath,
        JSON.stringify({
          processId,
          bookmark: saved,
          target,
        }),
      );
      if (forceKill) process.kill(processId, 'SIGKILL');
      else await browser.tauri.execute(({ core }) => core.invoke('app_e2e_request_exit'));
    });
  } else {
    it('restores the exact file and catalogue references through the real Undo command in a different process', async () => {
      const state = decodeState(JSON.parse(await readFile(statePath, 'utf8')));
      const processId = Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
      expect(processId).not.toBe(state.processId);
      try {
        await $('[data-testid="atlas-app"]').waitForDisplayed();
        await showBalancedChrome();
        const alreadyRestored = interruption === 1 || interruption >= 4;
        await browser
          .waitUntil(async () => (await view()).assets.length === (alreadyRestored ? 3 : 2))
          .catch(async (cause: unknown) => {
            const detail = await browser.tauri.execute(({ core }) =>
              core
                .invoke('photo_e2e_trash_recovery_probe')
                .then(() => 'recovered')
                .catch(String),
            );
            throw new Error(`${String(cause)}; native recovery: ${detail}`);
          });
        expect((await view()).query.queryId).toBe(state.bookmark.queryId);
        expect(await browser.tauri.execute(({ core }) => core.invoke('photo_e2e_trash_undo_available'))).toBe(
          !alreadyRestored,
        );
        if (!alreadyRestored) {
          expect(await readdir(paths[0]!)).toEqual([]);
          await command('undo-trash');
          await browser.waitUntil(async () => (await view()).assets.length === 3, {
            timeout: 90_000,
            timeoutMsg: 'Durable trash Undo did not restore the location after process restart',
          });
        }
        const restored = await view();
        expect(restored.query.queryId).toBe(state.bookmark.queryId);
        expect(restored.assets.find((row) => row.locationKey === state.target.locationKey)).toMatchObject({
          assetId: state.target.assetId,
          displayItemId: state.target.displayItemId,
          rating: 5,
          favorite: true,
          label: 'yellow',
          missing: false,
        });
        const native = await browser.tauri.execute(
          async ({ core }, row) => ({
            page: await core.invoke('library_browse_page', { rootId: row.rootId, offset: 0, limit: 10 }),
            note: await core.invoke('library_read_asset_note', { assetId: row.assetId }),
          }),
          state.target,
        );
        expect(Schema.decodeUnknownSync(BrowsePageSchema)(native.page).assets[0]).toMatchObject({
          assetId: state.target.assetId,
          locationKey: state.target.locationKey,
          canvasRect: [12, 24, 320, 180],
        });
        expect(Reflect.get(native.note ?? {}, 'note')).toBe('Durable trash note');
        expect(
          (await readFile(join(paths[0]!, state.target.fileName))).equals(
            await readFile(join(fixtureDirectory, 'restart.png')),
          ),
        ).toBe(true);
      } finally {
        // Failed pre-fix runs must recover only the UUID-named owned fixture, never a user trash item.
        await cleanupOwnedFixture(state.target);
        await writeFile(statePath, JSON.stringify({ ...state, processId }));
      }
      await browser.tauri.execute(({ core }) => core.invoke('app_e2e_request_exit'));
    });
  }
});
