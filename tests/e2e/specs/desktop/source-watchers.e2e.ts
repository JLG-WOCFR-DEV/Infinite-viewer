import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const WatchedSourcesSchema = Schema.Array(Schema.Tuple(Schema.UUID, Schema.UUID));

describe('native multi-source watchers', () => {
  it('watches both real folders, cancels queued watch work independently and restores chosen sources', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-watch-'));
    const first = join(directory, 'first');
    const second = join(directory, 'second');
    let rootsForCleanup: string[] = [];
    const samples = resolve(
      import.meta.dirname,
      '../../../../apps/desktop/src-tauri/resources/sample-library',
    );
    try {
      await mkdir(first);
      await mkdir(second);
      const image = await readFile(join(samples, '01-horizon.png'));
      await writeFile(join(first, 'original.png'), image);
      await writeFile(join(second, 'original.png'), image);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const setup = await browser.tauri.execute(
        async ({ core }, paths) => {
          const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths });
          const batch = await core.invoke('library_prepare_source_folders', { batchGrantId });
          const roots = Reflect.get(batch ?? {}, 'sourceIds');
          const grants = Reflect.get(batch ?? {}, 'scanGrants');
          if (!Array.isArray(roots) || !Array.isArray(grants)) throw new Error('Missing admitted sources');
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
          return { roots, watched: await core.invoke('library_e2e_watched_sources') };
        },
        [first, second],
      );
      const roots = setup.roots.map(String);
      rootsForCleanup = roots;
      expect(setup.watched).toEqual(expect.arrayContaining(roots.map((root) => [root, expect.any(String)])));
      await Promise.all([
        writeFile(join(first, 'added.png'), image),
        writeFile(join(second, 'added.png'), image),
      ]);
      const changed = await browser.tauri.execute(async ({ core }, ids) => {
        const waitForTotal = async (rootId: string, total: number) => {
          for (let attempt = 0; attempt < 150; attempt += 1) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
            const payload = await core.invoke('library_e2e_source_watch_snapshot', { rootId });
            if (
              Reflect.get(payload ?? {}, 'catalogTotal') === total &&
              Reflect.get(payload ?? {}, 'error') === null
            )
              return payload;
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling observes the native OS watcher asynchronously.
            await new Promise((resolvePoll) => setTimeout(resolvePoll, 20));
          }
          throw new Error(`Watcher did not reconcile source ${rootId}`);
        };
        return Promise.all(ids.map((root) => waitForTotal(root, 2)));
      }, roots);
      expect(changed).toHaveLength(2);
      await rm(join(first, 'added.png'));
      const reconciled = await browser.tauri.execute(async ({ core }, ids) => {
        for (let attempt = 0; attempt < 150; attempt += 1) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
          const payload = await core.invoke('library_e2e_source_watch_snapshot', { rootId: ids[0] });
          if (Reflect.get(payload ?? {}, 'catalogTotal') === 1)
            return {
              payload,
              // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
              other: await core.invoke('library_browse_page', { rootId: ids[1], offset: 0, limit: 10 }),
            };
          // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling waits for catalogue reconciliation after a real filesystem deletion.
          await new Promise((resolvePoll) => setTimeout(resolvePoll, 20));
        }
        throw new Error('Deleted file was not reconciled');
      }, roots);
      expect(Reflect.get(reconciled.payload ?? {}, 'removedLocationCount')).toBe(1);
      expect(Reflect.get(reconciled.other ?? {}, 'total')).toBe(2);
      // Prepare a long scan while its watcher is stopped, so fixture writes do not race its pause.
      await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }),
        roots[0],
      );
      await Promise.all(
        Array.from({ length: 259 }, (_, index) => writeFile(join(first, `hold-${index}.png`), image)),
      );
      const blocked = await browser.tauri.execute(async ({ core }, ids) => {
        const scanId = crypto.randomUUID();
        const grant = await core.invoke('library_set_source_scan_depth', { rootId: ids[0], depth: 'direct' });
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing progress callback');
        let reachedBatch: (() => void) | undefined;
        const batch = new Promise<void>((resolveBatch) => {
          reachedBatch = resolveBatch;
        });
        const callback = Reflect.apply(transform, internals, [
          (raw: unknown) => {
            const payload = Reflect.get(raw ?? {}, 'message') ?? raw;
            if (Number(Reflect.get(payload ?? {}, 'processedCount')) >= 256) reachedBatch?.();
          },
        ]);
        await core.invoke('library_e2e_arm_scan_pause', { scanId });
        const running = core
          .invoke('library_scan_source', {
            payload: {
              rootId: ids[0],
              scanId,
              folderGrantId: Reflect.get(grant ?? {}, 'folderGrantId'),
            },
            onProgress: `__CHANNEL__:${String(callback)}`,
          })
          .then(
            (result) => ({ result, error: null }),
            (error: unknown) => ({ result: null, error: String(error) }),
          );
        try {
          await Promise.race([
            batch,
            running.then(() => {
              throw new Error('Scan ended before paused batch');
            }),
            new Promise((_, reject) =>
              setTimeout(() => reject(new Error('Paused batch not reached')), 5_000),
            ),
          ]);
          await core.invoke('library_e2e_inject_watch_overflow', { rootId: ids[1] });
          let queued = false;
          for (let attempt = 0; attempt < 100; attempt += 1) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
            // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
            const states = await core.invoke('library_source_scan_snapshot');
            if (
              Array.isArray(states) &&
              states.some(
                (state) =>
                  Reflect.get(state ?? {}, 'rootId') === ids[1] &&
                  Reflect.get(state ?? {}, 'state') === 'queued',
              )
            ) {
              queued = true;
              break;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling observes watch registration behind a deliberately held catalogue permit.
            await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
          }
          if (!queued) throw new Error('Watcher rescan never queued');
          const stopped = await core.invoke('library_e2e_stop_source_watch', { rootId: ids[1] });
          let states: unknown = [];
          for (let attempt = 0; attempt < 100; attempt += 1) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
            states = await core.invoke('library_source_scan_snapshot');
            if (
              Array.isArray(states) &&
              states.length === 1 &&
              Reflect.get(states[0] ?? {}, 'scanId') === scanId
            )
              break;
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling proves cancelled queued work leaves before the running scan is released.
            await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
          }
          const late = await core.invoke('library_e2e_source_watch_snapshot', { rootId: ids[1] });
          await core.invoke('library_e2e_release_scan_pause', { scanId });
          const completed = await running;
          return {
            stopped,
            states,
            late,
            completed,
            watched: await core.invoke('library_e2e_watched_sources'),
          };
        } finally {
          await core.invoke('library_e2e_release_scan_pause', { scanId });
        }
      }, roots);
      expect(blocked.stopped).toBe(true);
      expect(blocked.states).toHaveLength(1);
      expect(blocked.late).toBeNull();
      expect(blocked.completed.error).toBeNull();
      expect(
        Schema.decodeUnknownSync(WatchedSourcesSchema)(blocked.watched).filter((entry) =>
          roots.includes(entry[0]),
        ),
      ).toHaveLength(1);
      await writeFile(join(second, 'unwatched.png'), image);
      const restored = await browser.tauri.execute(async ({ core }, ids) => {
        await new Promise((resolveWait) => setTimeout(resolveWait, 500));
        const before = await core.invoke('library_browse_page', { rootId: ids[1], offset: 0, limit: 10 });
        await core.invoke('library_open_last_library', { limit: 10 });
        const watched = await core.invoke('library_e2e_watched_sources');
        await core.invoke('library_e2e_inject_watch_overflow', { rootId: ids[1] });
        for (let attempt = 0; attempt < 150; attempt += 1) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Sequential native polling observes a bounded lifecycle transition.
          const payload = await core.invoke('library_e2e_source_watch_snapshot', { rootId: ids[1] });
          if (Reflect.get(payload ?? {}, 'catalogTotal') === 3) return { before, watched, payload };
          // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling waits for a restored native watcher to catch up.
          await new Promise((resolvePoll) => setTimeout(resolvePoll, 20));
        }
        throw new Error('Restored watcher did not rescan');
      }, roots);
      expect(Reflect.get(restored.before ?? {}, 'total')).toBe(2);
      expect(restored.watched).toEqual(
        expect.arrayContaining(roots.map((root) => [root, expect.any(String)])),
      );
      const originalSecond = Schema.decodeUnknownSync(WatchedSourcesSchema)(setup.watched).find(
        (entry) => Array.isArray(entry) && entry[0] === roots[1],
      );
      const restoredSecond = Schema.decodeUnknownSync(WatchedSourcesSchema)(restored.watched).find(
        (entry) => Array.isArray(entry) && entry[0] === roots[1],
      );
      expect(restoredSecond?.[1]).not.toBe(originalSecond?.[1]);
      expect(JSON.stringify([changed, blocked, restored])).not.toContain(directory);
      expect((await readFile(join(first, 'original.png'))).equals(image)).toBe(true);
      expect((await readFile(join(second, 'original.png'))).equals(image)).toBe(true);
    } finally {
      try {
        if (rootsForCleanup.length > 0) {
          await browser.tauri.execute(
            async ({ core }, roots) =>
              Promise.all(roots.map((rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }))),
            rootsForCleanup,
          );
        }
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  });
});
