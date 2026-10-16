import {
  ChosenSourcesSchema,
  SourceFolderBatchSchema,
  SourceQueryPageSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native folder batch admission', () => {
  it('admits real folders in explicit order, binds scans and rejects partial or repeated capabilities', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-folder-batch-'));
    const first = join(directory, 'first');
    const second = join(directory, 'second');
    const samples = resolve(
      import.meta.dirname,
      '../../../../apps/desktop/src-tauri/resources/sample-library',
    );
    try {
      await mkdir(first);
      await mkdir(second);
      const image = await readFile(join(samples, '01-horizon.png'));
      await writeFile(join(first, 'image2.png'), image);
      await writeFile(join(second, 'image1.png'), image);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(
        async ({ core }, paths) => {
          const previouslyChosen = await core.invoke('library_list_chosen_sources');
          const rejected = async (command: string, args: Record<string, unknown>) => {
            try {
              await core.invoke(command, args);
              return false;
            } catch {
              return true;
            }
          };
          const duplicateRejected = await rejected('library_e2e_grant_folders', {
            paths: [paths[0], paths[0]],
          });
          const oversizedRejected = await rejected('library_e2e_grant_folders', {
            paths: Array.from({ length: 25 }, () => paths[0]),
          });
          const mixedRejected = await rejected('library_e2e_grant_folders', { paths: [paths[0], paths[2]] });
          const batchGrantId = await core.invoke('library_e2e_grant_folders', {
            paths: [paths[1], paths[0]],
          });
          const batch = await core.invoke('library_prepare_source_folders', { batchGrantId });
          const reusedRejected = await rejected('library_prepare_source_folders', { batchGrantId });
          const grants = Reflect.get(batch ?? {}, 'scanGrants');
          const roots = Reflect.get(batch ?? {}, 'sourceIds');
          if (!Array.isArray(grants) || !Array.isArray(roots)) throw new Error('Missing folder batch');
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transform = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transform !== 'function') throw new Error('Missing scan progress callback');
          const callbackId = Reflect.apply(transform, internals, [() => undefined]);
          const onProgress = `__CHANNEL__:${String(callbackId)}`;
          const scan = (grant: unknown) =>
            core.invoke('library_scan_folder', {
              folderGrantId: Reflect.get(grant ?? {}, 'folderGrantId'),
              scanId: crypto.randomUUID(),
              onProgress,
            });
          const scans = await Promise.all(grants.map(scan));
          const scanReuseRejected = await rejected('library_scan_folder', {
            folderGrantId: Reflect.get(grants[0] ?? {}, 'folderGrantId'),
            scanId: crypto.randomUUID(),
            onProgress,
          });
          const scope = await core.invoke('library_set_source_scan_depth', {
            rootId: roots[1],
            depth: 'recursive',
          });
          await core.invoke('library_discard_folder_grant', {
            folderGrantId: Reflect.get(scope ?? {}, 'folderGrantId'),
          });
          const nextId = await core.invoke('library_e2e_grant_folders', { paths: [paths[0], paths[1]] });
          const again = await core.invoke('library_prepare_source_folders', { batchGrantId: nextId });
          const nextGrants = Reflect.get(again ?? {}, 'scanGrants');
          if (!Array.isArray(nextGrants)) throw new Error('Missing repeated batch grants');
          const folderGrantId = Reflect.get(nextGrants[0] ?? {}, 'folderGrantId');
          const discarded = await core.invoke('library_discard_folder_grant', { folderGrantId });
          const secondDiscard = await core.invoke('library_discard_folder_grant', { folderGrantId });
          const discardedScanRejected = await rejected('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress,
          });
          await core.invoke('library_discard_folder_grant', {
            folderGrantId: Reflect.get(nextGrants[1] ?? {}, 'folderGrantId'),
          });
          const query = await core.invoke('library_create_source_query', { sourceIds: roots });
          const page = await core.invoke('library_browse_source_query', {
            payload: {
              queryId: Reflect.get(query ?? {}, 'queryId'),
              expectedRevision: Reflect.get(query ?? {}, 'revision'),
              filter: { minimumRating: null, favoriteOnly: false, label: null },
              sort: { field: 'name', direction: 'asc' },
              offset: 0,
              limit: 20,
            },
          });
          const json = JSON.stringify([batch, again, page]);
          return {
            batch,
            previouslyChosen,
            again,
            page,
            scanRootIds: scans.map((result) => Reflect.get(result ?? {}, 'rootId')),
            duplicateRejected,
            oversizedRejected,
            mixedRejected,
            reusedRejected,
            scanReuseRejected,
            discarded,
            secondDiscard,
            discardedScanRejected,
            privateEvidenceAbsent:
              paths.every((path) => !json.includes(path)) &&
              !json.includes('absolutePath') &&
              !json.includes('pathKey'),
          };
        },
        [first, second, join(first, 'image2.png')],
      );
      const batch = Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.batch);
      const previouslyChosen = Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.previouslyChosen);
      const again = Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.again);
      const page = Schema.decodeUnknownSync(SourceQueryPageSchema)(proof.page);
      expect(
        batch.chosenSources
          .filter((source) => batch.sourceIds.includes(source.rootId))
          .map((source) => source.name),
      ).toEqual(['second', 'first']);
      expect(batch.chosenSources.map((source) => source.rootId)).toEqual([
        ...previouslyChosen.map((source) => source.rootId),
        ...batch.sourceIds,
      ]);
      expect(proof.scanRootIds).toEqual(batch.sourceIds);
      expect(again.sourceIds).toEqual(batch.sourceIds.toReversed());
      expect(again.chosenSources.map((source) => source.rootId)).toEqual(
        batch.chosenSources.map((source) => source.rootId),
      );
      expect(again.scanGrants[0]?.depth).toBe('recursive');
      expect(page.catalogTotal).toBe(2);
      expect(page.items.map((item) => item.asset.fileName)).toEqual(['image1.png', 'image2.png']);
      expect(proof.duplicateRejected).toBe(true);
      expect(proof.oversizedRejected).toBe(true);
      expect(proof.mixedRejected).toBe(true);
      expect(proof.reusedRejected).toBe(true);
      expect(proof.scanReuseRejected).toBe(true);
      expect(proof.discarded).toBe(true);
      expect(proof.secondDiscard).toBe(false);
      expect(proof.discardedScanRejected).toBe(true);
      expect(proof.privateEvidenceAbsent).toBe(true);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
