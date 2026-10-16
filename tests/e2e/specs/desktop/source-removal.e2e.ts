import {
  SourceFolderBatchSchema,
  SourceQueryPageSchema,
  SourceQuerySchema,
  SourceRemovalSchema,
  SourceScanResultSchema,
  SourceScanStatesSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native chosen-source removal', () => {
  it('retires only its watch, scans and pending capabilities while keeping originals and catalogue edits', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-removal-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    let roots: string[] = [];
    const image = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(paths.map((path) => mkdir(path)));
      await Promise.all(paths.map((path) => writeFile(join(path, 'original.png'), image)));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const setup = await browser.tauri.execute(async ({ core }, folders) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const batch = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const grants = Reflect.get(batch ?? {}, 'scanGrants');
        const ids = Reflect.get(batch ?? {}, 'sourceIds');
        if (!Array.isArray(grants) || !Array.isArray(ids)) throw new Error('Missing source batch');
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing progress callback');
        const callback = Reflect.apply(transform, internals, [() => undefined]);
        await Promise.all(
          grants.map((grant) =>
            core.invoke('library_scan_source', {
              payload: {
                rootId: Reflect.get(grant ?? {}, 'rootId'),
                folderGrantId: Reflect.get(grant ?? {}, 'folderGrantId'),
                scanId: crypto.randomUUID(),
              },
              onProgress: `__CHANNEL__:${String(callback)}`,
            }),
          ),
        );
        await core.invoke('library_e2e_stop_source_watch', { rootId: ids[0] });
        return batch;
      }, paths);
      const batch = Schema.decodeUnknownSync(SourceFolderBatchSchema)(setup);
      roots = [...batch.sourceIds];
      await Promise.all(
        Array.from({ length: 259 }, (_, index) => writeFile(join(paths[0]!, `hold-${index}.png`), image)),
      );
      const proof = await browser.tauri.execute(
        async ({ core }, input) => {
          const [first, second] = input.ids;
          const rejected = async (command: string, args: Record<string, unknown>) => {
            try {
              await core.invoke(command, args);
              return false;
            } catch {
              return true;
            }
          };
          await core.invoke('library_open_library', { rootId: first, limit: 10 });
          const page = await core.invoke('library_browse_page', { rootId: first, offset: 0, limit: 10 });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets)) throw new Error('Missing original catalogue asset');
          const assetId = String(Reflect.get(assets[0] ?? {}, 'assetId'));
          await core.invoke('library_update_classification', {
            payload: { assetId, rating: 5, favorite: true, label: 'yellow' },
          });
          await core.invoke('library_set_asset_note', {
            payload: { assetId, note: 'Keep after chosen-source removal' },
          });
          const query = await core.invoke('library_create_source_query', { sourceIds: input.ids });
          const queryId = Reflect.get(query ?? {}, 'queryId');
          const pendingBatch = await core.invoke('library_e2e_grant_folders', { paths: input.paths });
          const unused = await core.invoke('library_set_source_scan_depth', {
            rootId: first,
            depth: 'direct',
          });
          const active = await core.invoke('library_set_source_scan_depth', {
            rootId: first,
            depth: 'direct',
          });
          const other = await core.invoke('library_set_source_scan_depth', {
            rootId: second,
            depth: 'direct',
          });
          const scanId = crypto.randomUUID();
          const otherId = crypto.randomUUID();
          let batchReady: (() => void) | null = null;
          const reachedBatch = new Promise<void>((resolveBatch) => {
            batchReady = resolveBatch;
          });
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transform = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transform !== 'function') throw new Error('Missing progress callback');
          const callback = Reflect.apply(transform, internals, [
            (raw: unknown) => {
              const progress = typeof raw === 'object' && raw !== null ? Reflect.get(raw, 'message') : null;
              if (
                Reflect.get(progress ?? {}, 'scanId') === scanId &&
                Number(Reflect.get(progress ?? {}, 'processedCount')) >= 256
              )
                batchReady?.();
            },
          ]);
          const onProgress = `__CHANNEL__:${String(callback)}`;
          const observe = (rootId: unknown, grant: unknown, requestId: string) =>
            core
              .invoke('library_scan_source', {
                payload: {
                  rootId,
                  folderGrantId: Reflect.get(grant ?? {}, 'folderGrantId'),
                  scanId: requestId,
                },
                onProgress,
              })
              .then(
                (result) => ({ result, error: null }),
                (error: unknown) => ({ result: null, error: String(error) }),
              );
          await core.invoke('library_e2e_arm_scan_pause', { scanId });
          const running = observe(first, active, scanId);
          try {
            await Promise.race([
              reachedBatch,
              running.then((outcome) => {
                throw new Error(`Scan ended before pause: ${outcome.error}`);
              }),
              new Promise<never>((_resolve, reject) =>
                setTimeout(() => reject(new Error('Scan never paused')), 5_000),
              ),
            ]);
            const pending = observe(second, other, otherId);
            let queued = false;
            for (let attempt = 0; attempt < 100; attempt += 1) {
              // oxlint-disable-next-line eslint/no-await-in-loop -- Observe native admission behind the deliberately paused source.
              const states = await core.invoke('library_source_scan_snapshot');
              if (
                Array.isArray(states) &&
                states.some(
                  (state) =>
                    Reflect.get(state ?? {}, 'scanId') === otherId &&
                    Reflect.get(state ?? {}, 'state') === 'queued',
                )
              ) {
                queued = true;
                break;
              }
              // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling yields between native lifecycle observations.
              await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
            }
            if (!queued) throw new Error('Other source never queued');
            const removal = await core.invoke('library_remove_chosen_source', { rootId: first });
            const cancelled = await running;
            const completed = await pending;
            const revokedBatch = await rejected('library_prepare_source_folders', {
              batchGrantId: pendingBatch,
            });
            const revokedGrant = await rejected('library_scan_source', {
              payload: {
                rootId: first,
                folderGrantId: Reflect.get(unused ?? {}, 'folderGrantId'),
                scanId: crypto.randomUUID(),
              },
              onProgress,
            });
            const reduced = await core.invoke('library_read_source_query', { queryId });
            const repeat = await core.invoke('library_remove_chosen_source', { rootId: first });
            const repeatedQuery = await core.invoke('library_read_source_query', { queryId });
            const aggregate = await core.invoke('library_browse_source_query', {
              payload: {
                queryId,
                expectedRevision: Reflect.get(repeatedQuery ?? {}, 'revision'),
                filter: { minimumRating: null, favoriteOnly: false, label: null },
                sort: { field: 'name', direction: 'asc' },
                offset: 0,
                limit: 10,
              },
            });
            const retained = await core.invoke('library_browse_page', {
              rootId: first,
              offset: 0,
              limit: 300,
            });
            const note = await core.invoke('library_read_asset_note', { assetId });
            await core.invoke('library_open_last_library', { limit: 10 });
            const restored = await core.invoke('library_e2e_watched_sources');
            const lateWatch = await core.invoke('library_e2e_source_watch_snapshot', { rootId: first });
            const freshId = await core.invoke('library_e2e_grant_folders', { paths: [input.paths[0]] });
            const fresh = await core.invoke('library_prepare_source_folders', { batchGrantId: freshId });
            const freshGrants = Reflect.get(fresh ?? {}, 'scanGrants');
            if (!Array.isArray(freshGrants)) throw new Error('Missing explicitly renewed grant');
            const renewed = await observe(first, freshGrants[0], scanId);
            return {
              removal,
              cancelled,
              completed,
              revokedBatch,
              revokedGrant,
              reduced,
              repeat,
              repeatedQuery,
              aggregate,
              retained,
              note,
              restored,
              lateWatch,
              fresh,
              renewed,
              idle: await core.invoke('library_source_scan_snapshot'),
              assetId,
            };
          } finally {
            await core.invoke('library_e2e_release_scan_pause', { scanId });
          }
        },
        { ids: roots, paths },
      );
      const removal = Schema.decodeUnknownSync(SourceRemovalSchema)(proof.removal);
      expect(removal.removed).toBe(true);
      expect(removal.watchStopped).toBe(true);
      expect(removal.cancelledScanCount).toBe(1);
      expect(removal.discardedGrantCount).toBe(2);
      expect(removal.chosenSources.some((source) => source.rootId === roots[0])).toBe(false);
      expect(proof.cancelled.error).toContain('sourceScanCancelled');
      expect(proof.completed.error).toBeNull();
      expect(Schema.decodeUnknownSync(SourceScanResultSchema)(proof.completed.result).result.rootId).toBe(
        roots[1],
      );
      expect(proof.revokedBatch).toBe(true);
      expect(proof.revokedGrant).toBe(true);
      const reduced = Schema.decodeUnknownSync(SourceQuerySchema)(proof.reduced);
      expect(reduced.sourceIds).toEqual([roots[1]]);
      expect(Schema.decodeUnknownSync(SourceQuerySchema)(proof.repeatedQuery)).toEqual(reduced);
      expect(Schema.decodeUnknownSync(SourceRemovalSchema)(proof.repeat).removed).toBe(false);
      const aggregate = Schema.decodeUnknownSync(SourceQueryPageSchema)(proof.aggregate);
      expect(aggregate.total).toBe(1);
      expect(aggregate.items[0]?.asset.rootId).toBe(roots[1]);
      const retained = Reflect.get(proof.retained ?? {}, 'assets');
      expect(
        Array.isArray(retained) &&
          retained.some(
            (asset) =>
              Reflect.get(asset ?? {}, 'assetId') === proof.assetId &&
              Reflect.get(asset ?? {}, 'favorite') === true &&
              Reflect.get(asset ?? {}, 'rating') === 5,
          ),
      ).toBe(true);
      expect(Reflect.get(proof.note ?? {}, 'note')).toBe('Keep after chosen-source removal');
      expect(proof.restored).not.toEqual(expect.arrayContaining([[roots[0], expect.any(String)]]));
      expect(proof.restored).toEqual(expect.arrayContaining([[roots[1], expect.any(String)]]));
      expect(proof.lateWatch).toBeNull();
      expect(Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.fresh).sourceIds).toEqual([roots[0]]);
      expect(proof.renewed.error).toBeNull();
      expect(Schema.decodeUnknownSync(SourceScanStatesSchema)(proof.idle)).toEqual([]);
      expect(JSON.stringify(proof)).not.toContain(directory);
      expect(await readdir(paths[0]!)).toHaveLength(260);
      expect((await readFile(join(paths[0]!, 'original.png'))).equals(image)).toBe(true);
    } finally {
      try {
        await browser.tauri.execute(
          async ({ core }, ids) =>
            Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
          roots,
        );
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  });

  it('removes a disconnected last choice and keeps the explicit empty selection on automatic restoration', async function () {
    this.timeout(60_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-removal-offline-'));
    const folder = join(directory, 'offline');
    try {
      await mkdir(folder);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const rootId = await browser.tauri.execute(async ({ core }, path) => {
        const chosen = await core.invoke('library_list_chosen_sources');
        if (!Array.isArray(chosen)) throw new Error('Missing chosen sources');
        await Promise.all(
          chosen.map((source) =>
            core.invoke('library_remove_chosen_source', { rootId: Reflect.get(source ?? {}, 'rootId') }),
          ),
        );
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: [path] });
        const batch = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const ids = Reflect.get(batch ?? {}, 'sourceIds');
        if (!Array.isArray(ids)) throw new Error('Missing disconnected source identity');
        return String(ids[0]);
      }, folder);
      await rename(folder, join(directory, 'preserved'));
      const proof = await browser.tauri.execute(
        async ({ core }, id) => ({
          removal: await core.invoke('library_remove_chosen_source', { rootId: id }),
          reopened: await core.invoke('library_open_last_library', { limit: 10 }),
          watched: await core.invoke('library_e2e_watched_sources'),
        }),
        rootId,
      );
      const removal = Schema.decodeUnknownSync(SourceRemovalSchema)(proof.removal);
      expect(removal.removed).toBe(true);
      expect(removal.discardedGrantCount).toBe(1);
      expect(removal.chosenSources).toEqual([]);
      expect(proof.reopened).toBeNull();
      expect(proof.watched).not.toEqual(expect.arrayContaining([[rootId, expect.any(String)]]));
      expect(await readdir(directory)).toEqual(['preserved']);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
