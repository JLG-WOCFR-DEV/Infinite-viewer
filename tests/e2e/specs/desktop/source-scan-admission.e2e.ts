import {
  SourceFolderBatchSchema,
  SourceScanStatesSchema,
  SourceScanCancellationSchema,
  SourceScanResultSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native per-source scan admission', () => {
  it('cancels queued and running sources independently, releases their generations and preserves original files', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-admission-'));
    const first = join(directory, 'first');
    const second = join(directory, 'second');
    try {
      await mkdir(first);
      await mkdir(second);
      const image = await readFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
      );
      await Promise.all(
        Array.from({ length: 260 }, (_, index) => writeFile(join(first, `image${index}.png`), image)),
      );
      await writeFile(join(second, 'retained.png'), image);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(
        async ({ core }, paths) => {
          const batchId = await core.invoke('library_e2e_grant_folders', { paths });
          const batch = await core.invoke('library_prepare_source_folders', { batchGrantId: batchId });
          const grants = Reflect.get(batch ?? {}, 'scanGrants');
          const roots = Reflect.get(batch ?? {}, 'sourceIds');
          if (!Array.isArray(grants) || !Array.isArray(roots)) throw new Error('Missing source batch');
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transform = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transform !== 'function') throw new Error('Missing progress callback');
          const messages: unknown[] = [];
          let firstBatch: (() => void) | null = null;
          const reachedBatch = new Promise<void>((resolveBatch) => {
            firstBatch = resolveBatch;
          });
          const firstScanId = crypto.randomUUID();
          const secondScanId = crypto.randomUUID();
          const callback = Reflect.apply(transform, internals, [
            (raw: unknown) => {
              if (typeof raw !== 'object' || raw === null || !('message' in raw)) return;
              const progress = Reflect.get(raw, 'message');
              messages.push(progress);
              if (
                Reflect.get(progress ?? {}, 'scanId') === firstScanId &&
                Number(Reflect.get(progress ?? {}, 'processedCount')) >= 256
              )
                firstBatch?.();
            },
          ]);
          const onProgress = `__CHANNEL__:${String(callback)}`;
          const scan = (rootId: unknown, folderGrantId: unknown, scanId: string) =>
            core.invoke('library_scan_source', { payload: { rootId, folderGrantId, scanId }, onProgress });
          const observe = (rootId: unknown, folderGrantId: unknown, scanId: string) =>
            scan(rootId, folderGrantId, scanId).then(
              (result) => ({ succeeded: true, result, error: '' }),
              (error: unknown) => ({ succeeded: false, result: null, error: String(error) }),
            );
          const snapshot = async () => core.invoke('library_source_scan_snapshot');
          const waitForQueued = async (scanId: string) => {
            for (let attempt = 0; attempt < 100; attempt += 1) {
              // oxlint-disable-next-line eslint/no-await-in-loop -- Observe the real asynchronous admission before cancellation.
              const requests = await snapshot();
              if (
                Array.isArray(requests) &&
                requests.some(
                  (request) =>
                    Reflect.get(request ?? {}, 'scanId') === scanId &&
                    Reflect.get(request ?? {}, 'state') === 'queued',
                )
              )
                return requests;
              // oxlint-disable-next-line eslint/no-await-in-loop -- The bounded native polling loop yields between observations.
              await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
            }
            throw new Error('Source request was never queued');
          };
          await core.invoke('library_e2e_arm_scan_pause', { scanId: firstScanId });
          const running = observe(roots[0], Reflect.get(grants[0] ?? {}, 'folderGrantId'), firstScanId);
          try {
            await Promise.race([
              reachedBatch,
              running.then((outcome) => {
                throw new Error(`The running scan ended before its paused batch: ${outcome.error}`);
              }),
              new Promise<never>((_resolve, reject) =>
                setTimeout(
                  () => reject(new Error('The running source never published its paused batch')),
                  5000,
                ),
              ),
            ]);
            const pending = observe(roots[1], Reflect.get(grants[1] ?? {}, 'folderGrantId'), secondScanId);
            const queued = await waitForQueued(secondScanId);
            const cancelQueued = await core.invoke('library_cancel_source_scan', { rootId: roots[1] });
            const cancelledQueued = await Promise.race([
              pending,
              new Promise<never>((_resolve, reject) =>
                setTimeout(
                  () => reject(new Error('Queued cancellation waited for the running source')),
                  1500,
                ),
              ),
            ]);
            const afterQueuedCancel = await snapshot();
            const nextId = await core.invoke('library_e2e_grant_folders', { paths: [paths[1]] });
            const next = await core.invoke('library_prepare_source_folders', { batchGrantId: nextId });
            const nextGrants = Reflect.get(next ?? {}, 'scanGrants');
            if (!Array.isArray(nextGrants)) throw new Error('Missing retry grant');
            // Reusing the finished request ID must still allocate a fresh native generation.
            const remaining = observe(
              roots[1],
              Reflect.get(nextGrants[0] ?? {}, 'folderGrantId'),
              secondScanId,
            );
            const requeued = await waitForQueued(secondScanId);
            const cancelRunning = await core.invoke('library_cancel_source_scan', { rootId: roots[0] });
            const cancelledRunning = await running;
            const completedOther = await remaining;
            const idle = await snapshot();
            const firstPage = await core.invoke('library_browse_page', {
              rootId: roots[0],
              offset: 0,
              limit: 10,
            });
            const secondPage = await core.invoke('library_browse_page', {
              rootId: roots[1],
              offset: 0,
              limit: 10,
            });
            const json = JSON.stringify([
              batch,
              queued,
              cancelQueued,
              requeued,
              cancelRunning,
              completedOther,
            ]);
            return {
              batch,
              queued,
              cancelQueued,
              cancelledQueued,
              afterQueuedCancel,
              requeued,
              cancelRunning,
              cancelledRunning,
              completedOther,
              idle,
              firstPage,
              secondPage,
              privateEvidenceAbsent:
                paths.every((path) => !json.includes(path)) &&
                !json.includes('absolutePath') &&
                !json.includes('pathKey'),
            };
          } finally {
            await core.invoke('library_e2e_release_scan_pause', { scanId: firstScanId });
          }
        },
        [first, second],
      );
      const batch = Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.batch);
      const queued = Schema.decodeUnknownSync(SourceScanStatesSchema)(proof.queued);
      const requeued = Schema.decodeUnknownSync(SourceScanStatesSchema)(proof.requeued);
      const cancelQueued = Schema.decodeUnknownSync(SourceScanCancellationSchema)(proof.cancelQueued);
      const cancelRunning = Schema.decodeUnknownSync(SourceScanCancellationSchema)(proof.cancelRunning);
      expect(cancelQueued.rootId).toBe(batch.sourceIds[1]);
      expect(cancelQueued.requests).toHaveLength(1);
      expect(proof.cancelledQueued.succeeded).toBe(false);
      expect(proof.cancelledQueued.error).toContain('sourceScanCancelled');
      const stillRunning = Schema.decodeUnknownSync(SourceScanStatesSchema)(proof.afterQueuedCancel);
      expect(stillRunning).toHaveLength(1);
      expect(stillRunning[0]?.rootId).toBe(batch.sourceIds[0]);
      expect(stillRunning[0]?.state).toBe('running');
      const oldGeneration = queued.find((request) => request.rootId === batch.sourceIds[1]);
      const newGeneration = requeued.find((request) => request.rootId === batch.sourceIds[1]);
      expect(newGeneration?.scanId).toBe(oldGeneration?.scanId);
      expect(newGeneration?.generationId).not.toBe(oldGeneration?.generationId);
      expect(cancelRunning.requests).toHaveLength(1);
      expect(cancelRunning.rootId).toBe(batch.sourceIds[0]);
      expect(proof.cancelledRunning.succeeded).toBe(false);
      expect(proof.completedOther.succeeded).toBe(true);
      const completed = Schema.decodeUnknownSync(SourceScanResultSchema)(proof.completedOther.result);
      expect(completed.result.rootId).toBe(batch.sourceIds[1]);
      expect(completed.generationId).toBe(newGeneration?.generationId);
      expect(completed.result.discoveredCount).toBe(1);
      expect(Schema.decodeUnknownSync(SourceScanStatesSchema)(proof.idle)).toEqual([]);
      expect(Reflect.get(proof.firstPage ?? {}, 'total')).toBe(0);
      expect(Reflect.get(proof.secondPage ?? {}, 'total')).toBe(1);
      expect(proof.privateEvidenceAbsent).toBe(true);
      expect(await readdir(first)).toHaveLength(260);
      expect(await readdir(second)).toEqual(['retained.png']);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
