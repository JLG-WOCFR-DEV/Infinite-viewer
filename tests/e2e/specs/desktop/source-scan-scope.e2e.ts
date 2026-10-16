import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';
import {
  expectSourceScopeSelection,
  openSourceScanMenu,
  toggleSourceScanScope,
} from '../../source-scan-support';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native source scan scope', () => {
  it('persists the preference, rescans through the menu and preserves descendants and the direct Photo session', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-scan-'));
    const source = join(directory, 'source');
    const samples = resolve(
      import.meta.dirname,
      '../../../../apps/desktop/src-tauri/resources/sample-library',
    );
    try {
      await mkdir(join(source, 'nested'), { recursive: true });
      await writeFile(join(source, 'top-0.png'), await readFile(join(samples, '01-horizon.png')));
      await writeFile(join(source, 'top-1.png'), await readFile(join(samples, '02-portrait.png')));
      await writeFile(join(source, 'nested/child.png'), await readFile(join(samples, '03-grid.png')));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await activateDesktopE2EApp();
      await showBalancedChrome();
      const initial = await browser.tauri.execute(async ({ core }, path) => {
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing progress callback');
        const callbackId = Reflect.apply(transform, internals, [() => undefined]);
        const scan = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${String(callbackId)}`,
        });
        const rootId = String(Reflect.get(scan ?? {}, 'rootId'));
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 20 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 2) throw new Error('Initial source must be direct');
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new Error('Missing library bridge');
        const hydrate = Reflect.get(bridge, 'hydrateLibrary');
        const select = Reflect.get(bridge, 'selectLocation');
        if (typeof hydrate !== 'function' || typeof select !== 'function')
          throw new Error('Incomplete library bridge');
        Reflect.apply(hydrate, bridge, [{ rootId, rootPath: 'source', total: 2, offset: 0, assets }]);
        const selected = String(Reflect.get(assets[1] ?? {}, 'locationKey'));
        Reflect.apply(select, bridge, [selected]);
        return { rootId, selected };
      }, source);
      await toggleSourceScanScope(false);
      await expectSourceScopeSelection('top-1.png', initial.selected, 3);
      const persisted = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_read_source_scan_settings', { rootId }),
        initial.rootId,
      );
      expect(Reflect.get(persisted ?? {}, 'depth')).toBe('recursive');
      await toggleSourceScanScope(true);
      await openSourceScanMenu(false);
      const page = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 20 }),
        initial.rootId,
      );
      expect(Reflect.get(page ?? {}, 'total')).toBe(3);
      const assets = Reflect.get(page ?? {}, 'assets');
      expect(
        Array.isArray(assets) && assets.every((asset) => Reflect.get(asset ?? {}, 'missing') === false),
      ).toBe(true);
      await browser.keys('Escape');
      await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_e2e_inject_watch_overflow', { rootId }),
        initial.rootId,
      );
      await browser.waitUntil(
        async () => {
          const value = await browser.tauri.execute(async ({ core }) =>
            core.invoke('library_e2e_watch_snapshot'),
          );
          return (
            Reflect.get(value ?? {}, 'rootId') === initial.rootId &&
            Reflect.get(value ?? {}, 'overflowRescan') === true &&
            Reflect.get(value ?? {}, 'error') === null
          );
        },
        { timeoutMsg: 'Direct source watcher did not finish its rescan' },
      );
      const watched = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_e2e_watch_snapshot'),
      );
      expect(Reflect.get(watched ?? {}, 'discoveredCount')).toBe(2);
      expect(Reflect.get(watched ?? {}, 'catalogTotal')).toBe(3);
      // Opening an OS image starts its own direct folder session, not the source query.
      const session = await browser.tauri.execute(
        async ({ core }, path) => core.invoke('viewer_e2e_open_path', { path }),
        join(source, 'top-0.png'),
      );
      const snapshot = Reflect.get(session ?? {}, 'snapshot');
      expect(Reflect.get(snapshot ?? {}, 'total')).toBe(2);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
