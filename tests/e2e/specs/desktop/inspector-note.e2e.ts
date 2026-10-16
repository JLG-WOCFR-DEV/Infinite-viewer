import { expect } from '@wdio/globals';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';

describe('native inspector note persistence', () => {
  before(async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });
  it('persists an inspector Unicode note through native catalogue IPC', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-note-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(join(scanRoot, 'horizon.png'), png);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      const assets = Reflect.get(scan.page ?? {}, 'assets');
      if (!Array.isArray(assets) || assets.length === 0) throw new TypeError('Scan did not return assets');
      const assetId = String(Reflect.get(assets[0] ?? {}, 'assetId'));
      const note = 'Café d’été 日本語';
      const written = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('library_set_asset_note', { payload }),
        { assetId, note },
      );
      expect(Reflect.get(written ?? {}, 'note')).toBe(note);
      const stored = await browser.tauri.execute(
        async ({ core }, id) => core.invoke('library_read_asset_note', { assetId: id }),
        assetId,
      );
      expect(Reflect.get(stored ?? {}, 'note')).toBe(note);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const pageAssets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(pageAssets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets: pageAssets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      const field = $('[data-testid="inspector-note"]');
      await expect(field).toBeDisplayed();
      await field.waitUntil(async () => (await field.getValue()) === note, {
        timeout: 5_000,
        timeoutMsg: 'inspector did not load the persisted Unicode note',
      });
      await expect($('[data-testid="inspector-note-error"]')).not.toExist();
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });
});
