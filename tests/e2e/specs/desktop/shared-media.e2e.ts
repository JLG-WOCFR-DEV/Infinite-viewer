import { SourceFolderBatchSchema, SourceQueryPageSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native shared media residency', () => {
  it('loads one verified preview for two independent placements and retains it after removing either placement', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-shared-media-'));
    let roots: string[] = [];
    try {
      const bytes = await readFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
      );
      await writeFile(join(directory, 'source.png'), bytes);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const batch = await browser.tauri.execute(async ({ core }, path) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: [path] });
        const admitted = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const grants = Reflect.get(admitted ?? {}, 'scanGrants');
        if (!Array.isArray(grants) || grants.length !== 1) throw new Error('Missing scan grant');
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing scan callback');
        const callback = Reflect.apply(transform, internals, [() => undefined]);
        await core.invoke('library_scan_source', {
          payload: {
            rootId: Reflect.get(grants[0], 'rootId'),
            folderGrantId: Reflect.get(grants[0], 'folderGrantId'),
            scanId: crypto.randomUUID(),
          },
          onProgress: `__CHANNEL__:${String(callback)}`,
        });
        return admitted;
      }, directory);
      roots = [...Schema.decodeUnknownSync(SourceFolderBatchSchema)(batch).sourceIds];
      const page = await browser.tauri.execute(async ({ core }, sourceIds) => {
        const query = await core.invoke('library_create_source_query', { sourceIds });
        return core.invoke('library_browse_source_query', {
          payload: {
            queryId: Reflect.get(query ?? {}, 'queryId'),
            expectedRevision: Reflect.get(query ?? {}, 'revision'),
            filter: { minimumRating: null, favoriteOnly: false, label: null },
            sort: { field: 'name', direction: 'asc' },
            offset: 0,
            limit: 10,
          },
        });
      }, roots);
      const source = Schema.decodeUnknownSync(SourceQueryPageSchema)(page).items[0]?.asset;
      if (!source) throw new Error('Missing real source');
      const geometry = await browser.execute(() => {
        const rect = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
        if (!rect) throw new Error('Missing viewport');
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
          instanceCount: 2,
          layoutMode: 'canvas',
        };
      });
      const identifiers = await browser.execute(() => [crypto.randomUUID(), crypto.randomUUID()]);
      const assets = identifiers.map((itemId, index) => ({
        itemId,
        assetId: source.assetId,
        resource: { rootId: source.rootId, locationKey: source.locationKey },
        layoutIndex: index,
        aspectRatio: Number(source.width) / Number(source.height),
        quarterTurns: 0,
        straightenDegrees: 0,
        cropRect: index === 0 ? [0, 0, 0.5, 1] : [0.5, 0, 0.5, 1],
        cropEditing: false,
        cropAspectRatio: null,
        canvasRect: [index * 500, 0, 180, 120],
        selected: index === 0,
        active: index === 1,
        accessibilityLabel: `Placement ${index + 1}`,
      }));
      await browser.tauri.execute(
        async ({ core }, input) => {
          await core.invoke('viewport_sync', { payload: input.geometry });
          await core.invoke('viewport_set_scene', {
            payload: { assets: input.assets, totalAssets: 2, windowOffset: 0, windowLimit: 32 },
          });
          await core.invoke('media_worker_submit_preview', {
            assetId: input.source.assetId,
            locationKey: input.source.locationKey,
            geometryRevision: input.source.geometryRevision,
            maxEdge: 160,
            priority: 'focus',
            destination: 'viewport',
          });
        },
        { geometry, assets, source },
      );
      await browser.waitUntil(
        async () => {
          const surface = await browser.tauri.execute(({ core }) =>
            core.invoke('viewport_e2e_surface_snapshot'),
          );
          return Number(Reflect.get(surface ?? {}, 'texturedAssets')) === 1;
        },
        { timeout: 10_000, interval: 50, timeoutMsg: 'One shared resource was not uploaded' },
      );
      const before = await browser.tauri.execute(async ({ core }) => ({
        benchmark: await core.invoke('viewport_benchmark_snapshot'),
        accessibility: await core.invoke('viewport_accessibility_snapshot'),
      }));
      expect(Number(Reflect.get(before.benchmark ?? {}, 'instanceCount'))).toBe(2);
      expect(JSON.stringify(before.accessibility)).toContain(identifiers[0]);
      expect(JSON.stringify(before.accessibility)).toContain(identifiers[1]);
      const retained = await browser.tauri.execute(async ({ core }, second) => {
        await core.invoke('viewport_set_scene', {
          payload: {
            assets: [{ ...second, layoutIndex: 0 }],
            totalAssets: 1,
            windowOffset: 0,
            windowLimit: 32,
          },
        });
        return {
          surface: await core.invoke('viewport_e2e_surface_snapshot'),
          benchmark: await core.invoke('viewport_benchmark_snapshot'),
        };
      }, assets[1]);
      expect(Number(Reflect.get(retained.surface ?? {}, 'texturedAssets'))).toBe(1);
      expect(Number(Reflect.get(retained.benchmark ?? {}, 'instanceCount'))).toBe(1);
      const otherRetained = await browser.tauri.execute(async ({ core }, pair) => {
        await core.invoke('viewport_set_scene', {
          payload: { assets: pair, totalAssets: 2, windowOffset: 0, windowLimit: 32 },
        });
        await core.invoke('viewport_set_scene', {
          payload: { assets: [pair[0]], totalAssets: 1, windowOffset: 0, windowLimit: 32 },
        });
        return core.invoke('viewport_e2e_surface_snapshot');
      }, assets);
      expect(Number(Reflect.get(otherRetained ?? {}, 'texturedAssets'))).toBe(1);
      const unbound = await browser.tauri.execute(async ({ core }, input) => {
        await core.invoke('viewport_set_scene', {
          payload: { assets: [], totalAssets: 0, windowOffset: 0, windowLimit: 32 },
        });
        return core.invoke('viewport_load_cached_preview', {
          assetId: input.assetId,
          locationKey: input.locationKey,
          geometryRevision: input.geometryRevision,
          lod: 160,
          relativePath: null,
        });
      }, source);
      expect(unbound).toBeNull();
    } finally {
      await browser.tauri.execute(
        async ({ core }, ids) =>
          Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
        roots,
      );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
