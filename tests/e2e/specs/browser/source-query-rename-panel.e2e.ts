import { mkdir, writeFile } from 'node:fs/promises';
import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';

async function setup(total = 2): Promise<void> {
  await browser.url('/');
  await $('[data-testid="atlas-app"]').waitForDisplayed();
  await showBalancedChrome();
  await browser.execute((count) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const choose = Reflect.get(bridge ?? {}, 'setSourceFolderSelection');
    if (typeof choose !== 'function') throw new Error('Missing sources bridge');
    const prefix = '99000000-0000-4000-8000-';
    const id = (value: number) => `${prefix}${String(value).padStart(12, '0')}`;
    Reflect.apply(choose, bridge, [
      [1, 2].map((index) => ({
        rootId: id(index),
        rootPath: `Source ${index}`,
        total: Math.floor((count + 2 - index) / 2),
        offset: 0,
        assets: Array.from({ length: Math.floor((count + 2 - index) / 2) }, (_, row) => {
          const ordinal = row * 2 + index - 1;
          const name = count === 2 ? 'before.png' : `before-${String(ordinal).padStart(4, '0')}.png`;
          return {
            rootId: id(index),
            assetId: id(ordinal + 1000),
            locationKey: id(ordinal + 10000),
            layoutIndex: row,
            relativePath: name,
            fileName: name,
            mediaType: 'image/png',
            width: 8,
            height: 8,
            rating: 0,
            favorite: false,
            label: null,
            missing: false,
            geometryRevision: 0,
            quarterTurns: 0,
            straightenDegrees: 0,
            crop: null,
            previewCachePath: null,
            canvasRect: null,
          };
        }),
      })),
    ]);
  }, total);
  await $('[data-testid="library-add-folder"]').click();
  await browser.waitUntil(() =>
    browser.execute((count) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const rows = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
      return Array.isArray(rows) && rows.length > 0 && rows.length <= count;
    }, total),
  );
  await browser.waitUntil(() =>
    browser.execute((count) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSourceQueryOrderLength');
      return typeof read === 'function' && Reflect.apply(read, bridge, []) === count;
    }, total),
  );
  await browser.execute((count) => {
    if (count > 512) {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new Error('Missing viewport keyboard selection');
      listbox.focus();
      const mac = /Mac/.test(navigator.platform);
      listbox.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          code: 'KeyA',
          metaKey: mac,
          ctrlKey: !mac,
          bubbles: true,
          cancelable: true,
        }),
      );
      return;
    }
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
    const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
    if (typeof read !== 'function' || typeof select !== 'function')
      throw new Error('Missing query selection');
    const rows = Reflect.apply(read, bridge, []);
    if (!Array.isArray(rows)) throw new Error('Missing query rows');
    Reflect.apply(select, bridge, [rows.map((row) => Reflect.get(row ?? {}, 'displayItemId'))]);
  }, total);
  await $('[data-testid="command-palette-trigger"]').click();
  await $('[data-testid="command-palette-input"]').setValue('Renommer');
  await $('[data-testid="command-rename-selection"]').click();
  await $('[data-testid="rename-panel"]').waitForDisplayed();
}

describe('aggregate rename panel', () => {
  it('keeps large previews and journal reports bounded and reaches their final virtualized row', async () => {
    await setup(300);
    await $('[data-testid="rename-template"]').setValue('after-{seq:0000}.{ext}');
    await $('[data-testid="rename-preview"]').click();
    await expect($('[data-testid="rename-preview-count"]')).toHaveText('300');
    const geometry = await browser.execute(() => {
      const list = document.querySelector('[data-testid="rename-preview-list"]');
      if (!(list instanceof HTMLElement)) throw new Error('Missing preview list');
      return {
        clientHeight: list.clientHeight,
        scrollHeight: list.scrollHeight,
        rowCount: list.querySelectorAll('[data-testid="rename-preview-row"]').length,
        height: list.getBoundingClientRect().height,
      };
    });
    await mkdir('./artifacts/browser/screenshots', { recursive: true });
    await writeFile(
      './artifacts/browser/large-rename-preview-geometry.json',
      JSON.stringify(geometry, null, 2),
    );
    expect(geometry.clientHeight).toBeLessThanOrEqual(264);
    expect(geometry.height).toBeGreaterThan(0);
    expect(geometry.scrollHeight).toBe(300 * 44);
    expect(geometry.rowCount).toBeLessThanOrEqual(16);
    await browser.execute(() => {
      const list = document.querySelector('[data-testid="rename-preview-list"]');
      if (!(list instanceof HTMLElement)) throw new Error('Missing preview list');
      list.scrollTop = 150 * 44;
    });
    await $('[data-testid="rename-preview-row"][aria-posinset="151"]').waitForDisplayed();
    await browser.execute(() => {
      const list = document.querySelector('[data-testid="rename-preview-list"]');
      if (!(list instanceof HTMLElement)) throw new Error('Missing preview list');
      list.scrollTop = list.scrollHeight;
    });
    await expect($('[data-testid="rename-preview-row"][aria-posinset="300"]')).toHaveText(
      expect.stringContaining('after-0300.png'),
    );
    await browser.saveScreenshot('./artifacts/browser/screenshots/large-aggregate-rename-preview.png');
    await $('[data-testid="rename-confirm"]').click();
    await expect($('[data-testid="rename-complete"]')).toHaveText('300 fichiers renommés');
    await $('[data-testid="rename-close"]').click();
    await $('[data-testid="rename-history-undo"]').click();
    await expect($('[data-testid="rename-report-count"]')).toHaveText('300');
    const reportGeometry = await browser.execute(() => {
      const list = document.querySelector('[data-testid="rename-report-list"]');
      if (!(list instanceof HTMLElement)) throw new Error('Missing report list');
      const snapshot = {
        clientHeight: list.clientHeight,
        scrollHeight: list.scrollHeight,
        rowCount: list.querySelectorAll('[data-testid="rename-report-row"]').length,
      };
      list.scrollTop = list.scrollHeight;
      return snapshot;
    });
    expect(reportGeometry.clientHeight).toBeLessThanOrEqual(264);
    expect(reportGeometry.scrollHeight).toBe(300 * 44);
    expect(reportGeometry.rowCount).toBeLessThanOrEqual(16);
    await expect($('[data-testid="rename-report-row"][aria-posinset="300"]')).toHaveText(
      expect.stringContaining('Terminé'),
    );
    await $('[data-testid="rename-undo-preview"]').click();
    await expect($('[data-testid="rename-preview-row"][aria-posinset="1"]')).toBeDisplayed();
    await $('[data-testid="rename-undo-confirm"]').click();
    await expect($('[data-testid="rename-undo-complete"]')).toHaveText('300 noms d’origine rétablis');
  });

  it('confirms the full two-source preview and reopens journal Undo with preserved identities', async () => {
    await setup();
    await $('[data-testid="rename-template"]').setValue('after-{seq:00}.{ext}');
    await $('[data-testid="rename-preview"]').click();
    await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
    await expect($('[data-testid="rename-preview-list"]')).toHaveText(expect.stringContaining('Source 1'));
    await expect($('[data-testid="rename-preview-list"]')).toHaveText(expect.stringContaining('Source 2'));
    const previewRows = $$('[data-testid="rename-preview-row"]');
    expect((await previewRows[1]!.getLocation('y')) - (await previewRows[0]!.getLocation('y'))).toBe(44);
    await mkdir('./artifacts/browser/screenshots', { recursive: true });
    await browser.saveScreenshot('./artifacts/browser/screenshots/aggregate-rename-preview.png');
    await $('[data-testid="rename-confirm"]').click();
    await expect($('[data-testid="rename-complete"]')).toHaveText('2 fichiers renommés');
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="rename-open"]')).toBeFocused();
    await $('[data-testid="rename-history-undo"]').click();
    await expect($('[data-testid="rename-report-count"]')).toHaveText('2');
    await $('[data-testid="rename-undo-preview"]').click();
    await expect($('[data-testid="rename-preview-list"]')).toHaveText(expect.stringContaining('before.png'));
    await $('[data-testid="rename-undo-confirm"]').click();
    await expect($('[data-testid="rename-undo-complete"]')).toHaveText('2 noms d’origine rétablis');
    await $('[data-testid="rename-close"]').click();
    const result = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const selected = Reflect.get(bridge ?? {}, 'getSelection');
      if (typeof read !== 'function' || typeof selected !== 'function')
        throw new Error('Missing query state');
      const rows = Reflect.apply(read, bridge, []);
      const selection = Reflect.apply(selected, bridge, []);
      if (!Array.isArray(rows) || !selection || typeof selection !== 'object')
        throw new Error('Missing query snapshot');
      const selectedIds = Reflect.get(selection, 'selectedLocationKeys');
      if (!Array.isArray(selectedIds)) throw new Error('Missing selected identities');
      return {
        names: rows.map((row) => String(Reflect.get(row ?? {}, 'fileName'))),
        selectedCount: selectedIds.length,
      };
    });
    expect(result.names).toEqual(['before.png', 'before.png']);
    expect(result.selectedCount).toBe(2);
    await expect($('[data-testid="rename-history-undo"]')).not.toExist();
  });

  it('discards a late preview when the selection changes and returns to the same images', async () => {
    await setup();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const delay = Reflect.get(bridge ?? {}, 'setSourceQueryRenamePreviewDelay');
      if (typeof delay !== 'function') throw new Error('Missing rename delay fixture');
      Reflect.apply(delay, bridge, [400]);
    });
    await $('[data-testid="rename-preview"]').click();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
      if (typeof read !== 'function' || typeof select !== 'function')
        throw new Error('Missing selection fixture');
      const rows = Reflect.apply(read, bridge, []);
      if (!Array.isArray(rows)) throw new Error('Missing query rows');
      const ids = rows.map((row) => Reflect.get(row ?? {}, 'displayItemId'));
      Reflect.apply(select, bridge, [[ids[0]]]);
      Reflect.apply(select, bridge, [ids]);
    });
    await expect($('[data-testid="rename-panel"]')).not.toExist();
    await $('[data-testid="rename-open"]').click();
    await $('[data-testid="rename-preview"]').click();
    await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
    const counts = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSourceQueryRenameCounts');
      if (typeof read !== 'function') throw new Error('Missing command counts');
      return Reflect.apply(read, bridge, []);
    });
    expect(counts).toEqual({ preview: 2, execute: 0 });
  });
});
