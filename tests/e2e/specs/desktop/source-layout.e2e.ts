import { SourceFolderBatchSchema, SourceQueryPageSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native aggregate viewport layout', () => {
  it('uses query display IDs in Grid and Photo while preserving real resource IDs across representative changes', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-layout-'));
    const parent = join(directory, 'parent');
    const nested = join(parent, 'nested');
    const copy = join(directory, 'copy');
    let roots: string[] = [];
    try {
      await mkdir(nested, { recursive: true });
      await mkdir(copy);
      const image = await readFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
      );
      await Promise.all([
        writeFile(join(parent, 'image2.png'), image),
        writeFile(join(nested, 'image10.png'), image),
        writeFile(join(copy, 'image1.png'), image),
      ]);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const geometry = await browser.execute(() => {
        const rect = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
        if (!rect) throw new Error('Missing viewport geometry');
        return {
          windowWidth: window.innerWidth,
          windowHeight: window.innerHeight,
          viewport: {
            x: rect.x,
            y: rect.y,
            width: Math.max(1, rect.width),
            height: Math.max(1, rect.height),
          },
          dpiScale: window.devicePixelRatio,
          theme: 'dark',
          instanceCount: 3,
        };
      });
      const batch = await browser.tauri.execute(
        async ({ core }, paths) => {
          const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths });
          const admitted = await core.invoke('library_prepare_source_folders', { batchGrantId });
          const grants = Reflect.get(admitted ?? {}, 'scanGrants');
          if (!Array.isArray(grants)) throw new Error('Missing admitted grants');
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
          const ids = Reflect.get(admitted ?? {}, 'sourceIds');
          if (!Array.isArray(ids)) throw new Error('Missing source IDs');
          const recursive = await core.invoke('library_set_source_scan_depth', {
            rootId: ids[0],
            depth: 'recursive',
          });
          await core.invoke('library_scan_source', {
            payload: {
              rootId: ids[0],
              folderGrantId: Reflect.get(recursive ?? {}, 'folderGrantId'),
              scanId: crypto.randomUUID(),
            },
            onProgress: `__CHANNEL__:${String(callback)}`,
          });
          return admitted;
        },
        [parent, nested, copy],
      );
      roots = [...Schema.decodeUnknownSync(SourceFolderBatchSchema)(batch).sourceIds];
      const proof = await browser.tauri.execute(
        async ({ core }, input) => {
          const created = await core.invoke('library_create_source_query', { sourceIds: input.roots });
          const queryId = Reflect.get(created ?? {}, 'queryId');
          const filter = { minimumRating: null, favoriteOnly: false, label: null };
          const sort = { field: 'name', direction: 'asc' };
          const read = () => core.invoke('library_read_source_query', { queryId });
          const page = (revision: unknown) =>
            core.invoke('library_browse_source_query', {
              payload: { queryId, expectedRevision: revision, filter, sort, offset: 0, limit: 20 },
            });
          const scene = (paged: unknown, activeId?: string) => {
            const items = Reflect.get(paged ?? {}, 'items');
            if (!Array.isArray(items)) throw new Error('Missing aggregate page');
            return {
              sourceQueryContext: { queryId, revision: Reflect.get(paged ?? {}, 'revision'), filter, sort },
              totalAssets: Reflect.get(paged ?? {}, 'total'),
              windowOffset: 0,
              windowLimit: 32,
              assets: items.map((item) => {
                const asset = Reflect.get(item ?? {}, 'asset');
                const itemId = Reflect.get(item ?? {}, 'itemId');
                return {
                  itemId,
                  assetId: Reflect.get(asset ?? {}, 'assetId'),
                  resource: {
                    rootId: Reflect.get(asset ?? {}, 'rootId'),
                    locationKey: Reflect.get(asset ?? {}, 'locationKey'),
                  },
                  layoutIndex: Reflect.get(asset ?? {}, 'layoutIndex'),
                  aspectRatio:
                    Number(Reflect.get(asset ?? {}, 'width')) / Number(Reflect.get(asset ?? {}, 'height')),
                  quarterTurns: Reflect.get(asset ?? {}, 'quarterTurns'),
                  straightenDegrees: 0,
                  cropRect: [0, 0, 1, 1],
                  cropEditing: false,
                  cropAspectRatio: null,
                  canvasRect: null,
                  selected: itemId === activeId,
                  active: itemId === activeId,
                  accessibilityLabel: Reflect.get(asset ?? {}, 'fileName'),
                };
              }),
            };
          };
          const before = await page(Reflect.get(created ?? {}, 'revision'));
          const beforeItems = Reflect.get(before ?? {}, 'items');
          if (!Array.isArray(beforeItems)) throw new Error('Missing initial items');
          const shared = beforeItems.find(
            (item) => Reflect.get(Reflect.get(item ?? {}, 'asset') ?? {}, 'fileName') === 'image10.png',
          );
          const sharedId = String(Reflect.get(shared ?? {}, 'itemId'));
          await core.invoke('viewport_sync', { payload: { ...input.geometry, layoutMode: 'grid' } });
          await core.invoke('viewport_set_scene', { payload: scene(before, sharedId) });
          const grid = await core.invoke('viewport_grid_snapshot');
          const last = await core.invoke('viewport_navigate_grid', {
            payload: { currentItemId: null, direction: 'last' },
          });
          await core.invoke('viewport_sync', { payload: { ...input.geometry, layoutMode: 'focus' } });
          await core.invoke('viewport_set_scene', { payload: scene(before, sharedId) });
          const photo = await core.invoke('viewport_grid_snapshot');
          // oxlint-disable eslint/no-await-in-loop -- Bounded native polling observes cache commits and each completed render in order.
          const loadResourcePreview = async (
            item: unknown,
            layoutMode: 'grid' | 'focus',
            destination: 'viewport' | 'thumbnail',
          ) => {
            const asset = Reflect.get(item ?? {}, 'asset');
            const assetId = Reflect.get(asset ?? {}, 'assetId');
            const locationKey = Reflect.get(asset ?? {}, 'locationKey');
            const geometryRevision = Reflect.get(asset ?? {}, 'geometryRevision');
            await core.invoke('media_worker_submit_preview', {
              assetId,
              locationKey,
              geometryRevision,
              maxEdge: 160,
              priority: 'focus',
              destination,
            });
            for (let attempt = 0; attempt < 100; attempt += 1) {
              const current = await page(Reflect.get((await read()) ?? {}, 'revision'));
              const items = Reflect.get(current ?? {}, 'items');
              const cached = Array.isArray(items)
                ? items.find(
                    (entry) =>
                      Reflect.get(Reflect.get(entry ?? {}, 'asset') ?? {}, 'locationKey') === locationKey,
                  )
                : undefined;
              const relativePath = Reflect.get(Reflect.get(cached ?? {}, 'asset') ?? {}, 'previewCachePath');
              if (typeof relativePath === 'string') {
                const viewport = await core.invoke('viewport_load_cached_preview', {
                  assetId,
                  locationKey,
                  geometryRevision,
                  lod: 160,
                  relativePath,
                });
                let displayed: unknown;
                for (let frame = 0; frame < 50; frame += 1) {
                  await core.invoke('viewport_sync', { payload: { ...input.geometry, layoutMode } });
                  displayed = await core.invoke('viewport_displayed_preview');
                  if (Reflect.get(displayed ?? {}, 'storage') !== 'none') break;
                  await new Promise<void>((done) => setTimeout(done, 50));
                }
                return { viewport, displayed };
              }
              await new Promise<void>((done) => setTimeout(done, 50));
            }
            throw new Error('Real source preview was not cached');
          };
          // oxlint-enable eslint/no-await-in-loop
          const firstPreview = await loadResourcePreview(shared, 'focus', 'viewport');
          await core.invoke('library_update_classification', {
            payload: {
              assetId: Reflect.get(Reflect.get(shared ?? {}, 'asset') ?? {}, 'assetId'),
              rating: 4,
              favorite: true,
              label: null,
            },
          });
          let contentRejected = false;
          try {
            await core.invoke('viewport_set_scene', { payload: scene(before, sharedId) });
          } catch {
            contentRejected = true;
          }
          const classified = await page(Reflect.get((await read()) ?? {}, 'revision'));
          await core.invoke('viewport_set_scene', { payload: scene(classified, sharedId) });
          await core.invoke('library_remove_chosen_source', { rootId: input.roots[0] });
          const updated = await read();
          const after = await page(Reflect.get(updated ?? {}, 'revision'));
          let staleRejected = false;
          try {
            await core.invoke('viewport_set_scene', { payload: scene(classified, sharedId) });
          } catch {
            staleRejected = true;
          }
          const oldShared = scene(before, sharedId).assets.find((asset) => asset.itemId === sharedId);
          const bad = { ...scene(after, sharedId), assets: oldShared ? [oldShared] : [] };
          let wrongResourceRejected = false;
          try {
            await core.invoke('viewport_set_scene', { payload: bad });
          } catch {
            wrongResourceRejected = true;
          }
          await core.invoke('viewport_set_scene', { payload: scene(after, sharedId) });
          await core.invoke('viewport_sync', { payload: { ...input.geometry, layoutMode: 'grid' } });
          const restored = await core.invoke('viewport_grid_snapshot');
          const oldAsset = Reflect.get(shared ?? {}, 'asset');
          const retiredPreview = await core.invoke('viewport_load_cached_preview', {
            assetId: Reflect.get(oldAsset ?? {}, 'assetId'),
            locationKey: Reflect.get(oldAsset ?? {}, 'locationKey'),
            geometryRevision: Reflect.get(oldAsset ?? {}, 'geometryRevision'),
            lod: 160,
            relativePath: null,
          });
          const afterItems = Reflect.get(after ?? {}, 'items');
          const replacement = Array.isArray(afterItems)
            ? afterItems.find((item) => Reflect.get(item ?? {}, 'itemId') === sharedId)
            : undefined;
          const replacementPreview = await loadResourcePreview(replacement, 'grid', 'thumbnail');
          await core.invoke('library_remove_chosen_source', { rootId: input.roots[1] });
          await core.invoke('library_remove_chosen_source', { rootId: input.roots[2] });
          const emptyHeader = await core.invoke('library_read_source_query', { queryId });
          const emptyPage = await page(Reflect.get(emptyHeader ?? {}, 'revision'));
          await core.invoke('viewport_set_scene', { payload: scene(emptyPage, sharedId) });
          const emptyGrid = await core.invoke('viewport_grid_snapshot');
          return {
            before,
            after,
            grid,
            photo,
            last,
            restored,
            staleRejected,
            wrongResourceRejected,
            sharedId,
            contentRejected,
            firstPreview,
            retiredPreview,
            replacementPreview,
            emptyPage,
            emptyGrid,
          };
        },
        { roots, geometry },
      );
      const before = Schema.decodeUnknownSync(SourceQueryPageSchema)(proof.before);
      const after = Schema.decodeUnknownSync(SourceQueryPageSchema)(proof.after);
      expect(before.total).toBe(3);
      expect(after.total).toBe(2);
      expect(Reflect.get(proof.grid ?? {}, 'total')).toBe(3);
      expect(Reflect.get(proof.photo ?? {}, 'items')).toEqual(Reflect.get(proof.grid ?? {}, 'items'));
      expect(Reflect.get(proof.last ?? {}, 'itemId')).toBe(proof.sharedId);
      expect(after.items.find((item) => item.itemId === proof.sharedId)?.asset.rootId).toBe(roots[1]);
      expect(Reflect.get(proof.restored ?? {}, 'total')).toBe(2);
      expect(proof.staleRejected).toBe(true);
      expect(proof.contentRejected).toBe(true);
      expect(proof.wrongResourceRejected).toBe(true);
      expect(proof.firstPreview.viewport).not.toBeNull();
      expect(Reflect.get(proof.firstPreview.displayed ?? {}, 'itemId')).toBe(proof.sharedId);
      expect(Reflect.get(proof.firstPreview.displayed ?? {}, 'storage')).not.toBe('none');
      expect(proof.retiredPreview).toBeNull();
      expect(proof.replacementPreview.viewport).not.toBeNull();
      expect(Reflect.get(proof.replacementPreview.displayed ?? {}, 'itemId')).toBe(proof.sharedId);
      expect(Reflect.get(proof.replacementPreview.displayed ?? {}, 'storage')).not.toBe('none');
      expect(Schema.decodeUnknownSync(SourceQueryPageSchema)(proof.emptyPage).total).toBe(0);
      expect(Reflect.get(proof.emptyGrid ?? {}, 'total')).toBe(0);
      expect(Reflect.get(proof.emptyGrid ?? {}, 'items')).toEqual([]);
      expect(JSON.stringify(proof)).not.toContain(directory);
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
});
