import { expect } from '@wdio/globals';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { mkdtemp, readdir, rm, writeFile } from 'node:fs/promises';
import { browseLocationKeys, openNativeRenameFromSelection } from '../../native-library-fixture-support';

describe('native rename startup recovery', () => {
  before(async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });
  it('recovers an interrupted native rename through the desktop startup recovery path', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-restart-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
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
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await openNativeRenameFromSelection(browseLocationKeys(scan.page));
      await $('[data-testid="rename-template"]').setValue('restarted-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-error"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);

      const recovery = await browser.tauri.execute(async ({ core }) =>
        core.invoke('rename_e2e_run_startup_recovery'),
      );
      expect(Number(Reflect.get(recovery ?? {}, 'recovered'))).toBeGreaterThanOrEqual(1);
      expect((await readdir(scanRoot)).toSorted()).toEqual(['restarted-01.png', 'restarted-02.png']);

      const recovered = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('rename_operations_list', { payload: { rootId, limit: 25 } }),
        scan.rootId,
      );
      const operations = Reflect.get(recovered ?? {}, 'operations');
      expect(Array.isArray(operations)).toBe(true);
      if (!Array.isArray(operations)) throw new TypeError('Rename history is unavailable after restart');
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).toContain(
        'undo',
      );
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).not.toContain(
        'resume',
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });
});
