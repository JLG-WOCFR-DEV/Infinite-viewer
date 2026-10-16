import {
  ChosenSourcesSchema,
  SourceQueryPageSchema,
  SourceQueryItemsSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native aggregate source queries', () => {
  it('globally pages real folders, keeps overlapping image identity and preserves original catalogue edits', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-query-'));
    const parent = join(directory, 'parent');
    const child = join(parent, 'nested');
    const copy = join(directory, 'copy');
    const samples = resolve(
      import.meta.dirname,
      '../../../../apps/desktop/src-tauri/resources/sample-library',
    );
    try {
      await mkdir(child, { recursive: true });
      await mkdir(copy);
      const original = await readFile(join(samples, '01-horizon.png'));
      await writeFile(join(parent, 'image2.png'), original);
      await writeFile(join(child, 'image10.png'), original);
      await writeFile(join(copy, 'image1.png'), original);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(
        async ({ core }, paths) => {
          const previouslyChosen = await core.invoke('library_list_chosen_sources');
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transform = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transform !== 'function') throw new Error('Missing scan progress callback');
          const callbackId = Reflect.apply(transform, internals, [() => undefined]);
          const onProgress = `__CHANNEL__:${String(callbackId)}`;
          const scan = async (folderGrantId: unknown) =>
            core.invoke('library_scan_folder', { folderGrantId, scanId: crypto.randomUUID(), onProgress });
          const scanSource = async (path: string) => {
            const grant = await core.invoke('library_e2e_grant_folder', { path });
            const result = await scan(grant);
            return String(Reflect.get(result ?? {}, 'rootId'));
          };
          const roots = [
            await scanSource(paths[0]!),
            await scanSource(paths[1]!),
            await scanSource(paths[2]!),
          ];
          const chosen = await core.invoke('library_choose_catalog_sources', { sourceIds: roots });
          const listed = await core.invoke('library_list_chosen_sources');
          const created = await core.invoke('library_create_source_query', { sourceIds: roots });
          const queryId = String(Reflect.get(created ?? {}, 'queryId'));
          const read = async () => core.invoke('library_read_source_query', { queryId });
          const browse = async (revision: unknown, offset = 0, limit = 20, favoriteOnly = false) =>
            core.invoke('library_browse_source_query', {
              payload: {
                queryId,
                expectedRevision: revision,
                filter: { minimumRating: null, favoriteOnly, label: null },
                sort: { field: 'name', direction: 'asc' },
                offset,
                limit,
              },
            });
          const before = await browse(Reflect.get(created ?? {}, 'revision'));
          const recursiveGrant = await core.invoke('library_set_source_scan_depth', {
            rootId: roots[0],
            depth: 'recursive',
          });
          await scan(Reflect.get(recursiveGrant ?? {}, 'folderGrantId'));
          const query = await read();
          const after = await browse(Reflect.get(query ?? {}, 'revision'));
          const one = await browse(Reflect.get(query ?? {}, 'revision'), 1, 1);
          const items = Reflect.get(after ?? {}, 'items');
          if (!Array.isArray(items)) throw new Error('Missing aggregate items');
          const selectedIds = [items[2], items[0]].map((item) => String(Reflect.get(item ?? {}, 'itemId')));
          const resolveItems = async (revision: unknown, itemIds: string[]) =>
            core.invoke('library_read_source_query_items', {
              payload: {
                queryId,
                expectedRevision: revision,
                filter: { minimumRating: null, favoriteOnly: false, label: null },
                sort: { field: 'name', direction: 'asc' },
                itemIds,
              },
            });
          const selected = await resolveItems(Reflect.get(query ?? {}, 'revision'), selectedIds);
          const top = items.find(
            (item) => Reflect.get(Reflect.get(item ?? {}, 'asset') ?? {}, 'fileName') === 'image2.png',
          );
          const asset = Reflect.get(top ?? {}, 'asset');
          const assetId = String(Reflect.get(asset ?? {}, 'assetId'));
          await core.invoke('library_update_classification', {
            payload: { assetId, rating: 5, favorite: true, label: 'yellow' },
          });
          await core.invoke('library_set_asset_note', {
            payload: { assetId, note: 'Keep after membership removal' },
          });
          let staleRejected = false;
          let staleSelectionRejected = false;
          try {
            await browse(Reflect.get(query ?? {}, 'revision'));
          } catch {
            staleRejected = true;
          }
          try {
            await resolveItems(Reflect.get(query ?? {}, 'revision'), selectedIds);
          } catch {
            staleSelectionRejected = true;
          }
          const updated = await read();
          const favorite = await browse(Reflect.get(updated ?? {}, 'revision'), 0, 20, true);
          const reduced = await core.invoke('library_set_source_query_members', {
            queryId,
            expectedRevision: Reflect.get(updated ?? {}, 'revision'),
            sourceIds: [roots[1], roots[2]],
          });
          const reboundSelection = await resolveItems(Reflect.get(reduced ?? {}, 'revision'), selectedIds);
          const remaining = await browse(Reflect.get(reduced ?? {}, 'revision'));
          const originalPage = await core.invoke('library_browse_page', {
            rootId: roots[0],
            offset: 0,
            limit: 20,
          });
          const note = await core.invoke('library_read_asset_note', { assetId });
          const payloadText = JSON.stringify([
            chosen,
            before,
            after,
            one,
            favorite,
            remaining,
            selected,
            reboundSelection,
          ]);
          return {
            roots,
            previouslyChosen,
            chosen,
            listed,
            before,
            after,
            one,
            favorite,
            remaining,
            staleRejected,
            staleSelectionRejected,
            selected,
            reboundSelection,
            originalPage,
            note,
            privateEvidenceAbsent:
              paths.every((path) => !payloadText.includes(path)) &&
              !payloadText.includes('absolutePath') &&
              !payloadText.includes('pathKey'),
          };
        },
        [parent, child, copy],
      );
      const decode = Schema.decodeUnknownSync(SourceQueryPageSchema);
      const before = decode(proof.before);
      const chosen = Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.chosen);
      const previouslyChosen = Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.previouslyChosen);
      expect(Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.listed)).toEqual(chosen);
      expect(chosen.map((source) => source.rootId)).toEqual([
        ...previouslyChosen.map((source) => source.rootId),
        ...proof.roots,
      ]);
      expect(
        chosen.filter((source) => proof.roots.includes(source.rootId)).every((source) => source.available),
      ).toBe(true);
      const after = decode(proof.after);
      const one = decode(proof.one);
      const favorite = decode(proof.favorite);
      const remaining = decode(proof.remaining);
      const selected = Schema.decodeUnknownSync(SourceQueryItemsSchema)(proof.selected);
      const rebound = Schema.decodeUnknownSync(SourceQueryItemsSchema)(proof.reboundSelection);
      expect(selected.items).toEqual([after.items[2], after.items[0]]);
      expect(rebound.items).toEqual([remaining.items[1], remaining.items[0]]);
      expect(proof.staleSelectionRejected).toBe(true);
      expect(before.total).toBe(3);
      expect(after.catalogTotal).toBe(3);
      expect(after.items.map((item) => item.asset.fileName)).toEqual([
        'image1.png',
        'image2.png',
        'image10.png',
      ]);
      expect(one.items[0]?.asset.fileName).toBe('image2.png');
      expect(one.items[0]?.asset.layoutIndex).toBe(1);
      const sharedBefore = before.items.find((item) => item.asset.rootId === proof.roots[1]);
      const sharedAfter = after.items.find((item) => item.asset.fileName === 'image10.png');
      const sharedRemaining = remaining.items.find((item) => item.asset.fileName === 'image10.png');
      expect(sharedAfter?.asset.rootId).toBe(proof.roots[0]);
      expect(sharedAfter?.itemId).toBe(sharedBefore?.itemId);
      expect(sharedRemaining?.itemId).toBe(sharedBefore?.itemId);
      expect(sharedRemaining?.asset.rootId).toBe(proof.roots[1]);
      expect(remaining.total).toBe(2);
      expect(favorite.total).toBe(1);
      expect(favorite.catalogTotal).toBe(3);
      expect(proof.staleRejected).toBe(true);
      expect(Reflect.get(proof.originalPage ?? {}, 'total')).toBe(2);
      expect(Reflect.get(proof.note ?? {}, 'note')).toBe('Keep after membership removal');
      expect(proof.privateEvidenceAbsent).toBe(true);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
