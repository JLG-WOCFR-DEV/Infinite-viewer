import { expect } from '@wdio/globals';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { assertNativeQueryRenameNamespace } from '../../source-query-rename-support';

describe('native query rename read commands', () => {
  it('registers query history/status/report and refuses a completed operation owned by its real folder', async () => {
    const directory = await mkdtemp(join(tmpdir(), 'iv-query-rename-read-'));
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    let rootId: string | undefined;
    try {
      await writeFile(join(directory, 'before.png'), bytes);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing progress callback');
        const callbackId = Reflect.apply(transform, internals, [() => undefined]);
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scanned = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${String(callbackId)}`,
        });
        const root = String(Reflect.get(scanned ?? {}, 'rootId'));
        const page = await core.invoke('library_browse_page', { rootId: root, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) throw new Error('Missing scanned fixture');
        const asset = assets[0];
        await core.invoke('library_choose_catalog_sources', { sourceIds: [root] });
        const query = await core.invoke('library_create_source_query', { sourceIds: [root] });
        await core.invoke('library_e2e_stop_source_watch', { rootId: root });
        const preview = await core.invoke('rename_preview', {
          payload: {
            rootId: root,
            template: 'after.{ext}',
            selections: [
              {
                assetId: Reflect.get(asset ?? {}, 'assetId'),
                locationKey: Reflect.get(asset ?? {}, 'locationKey'),
              },
            ],
          },
        });
        await core.invoke('rename_execute', {
          payload: {
            previewId: Reflect.get(preview ?? {}, 'previewId'),
            planHash: Reflect.get(preview ?? {}, 'planHash'),
          },
        });
        return { rootId: root, queryId: String(Reflect.get(query ?? {}, 'queryId')) };
      }, directory);
      rootId = proof.rootId;
      expect((await readFile(join(directory, 'after.png'))).equals(bytes)).toBe(true);
      await assertNativeQueryRenameNamespace(proof.queryId, proof.rootId);
    } finally {
      if (rootId !== undefined)
        await browser.tauri.execute(
          ({ core }, id) => core.invoke('library_remove_chosen_source', { rootId: id }),
          rootId,
        );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
