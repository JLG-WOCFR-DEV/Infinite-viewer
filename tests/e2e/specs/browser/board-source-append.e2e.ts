import { expect } from '@wdio/globals';
import { BoardOperationPayloadSchema, SourceQuerySchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { showBalancedChrome } from '../../viewer-ui-support';

async function seedSources(kind: 'library' | 'query', total: number) {
  await browser.execute(
    (mode, count) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const method = Reflect.get(
        bridge ?? {},
        mode === 'query' ? 'setSourceFolderSelection' : 'hydrateLibrary',
      );
      if (typeof method !== 'function') throw new Error('Missing owned source fixture');
      const prefix = 'ad000000-0000-4000-8000-';
      const id = (value: number) => `${prefix}${String(value).padStart(12, '0')}`;
      const roots = mode === 'query' ? 2 : 1;
      const sources = Array.from({ length: roots }, (_source, sourceIndex) => {
        const size = Math.floor((count + roots - 1 - sourceIndex) / roots);
        return {
          rootId: id(sourceIndex + 1),
          rootPath: `Board source ${sourceIndex + 1}`,
          total: size,
          offset: 0,
          assets: Array.from({ length: size }, (_asset, row) => {
            const ordinal = row * roots + sourceIndex;
            const name = `image-${String(ordinal).padStart(5, '0')}.png`;
            return {
              rootId: id(sourceIndex + 1),
              assetId: id(ordinal + 100),
              locationKey: id(ordinal + 100_000),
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
        };
      });
      Reflect.apply(method, bridge, [mode === 'query' ? sources : sources[0]]);
    },
    kind,
    total,
  );
  if (kind === 'query') await $('[data-testid="library-add-folder"]').click();
  await browser.waitUntil(() =>
    browser.execute(
      (mode, count) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const get = Reflect.get(
          bridge ?? {},
          mode === 'query' ? 'getSourceQueryOrderLength' : 'getCatalogAssets',
        );
        const result: unknown = typeof get === 'function' ? Reflect.apply(get, bridge, []) : null;
        return mode === 'query' ? result === count : Array.isArray(result) && result.length === count;
      },
      kind,
      total,
    ),
  );
  if (kind === 'library') {
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const catalog = Reflect.get(bridge ?? {}, 'getCatalogAssets');
      const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
      const navigate = Reflect.get(bridge ?? {}, 'navigateBrowseWindow');
      if (typeof catalog !== 'function' || typeof select !== 'function' || typeof navigate !== 'function')
        throw new Error('Missing library selection fixture');
      const rows: unknown = Reflect.apply(catalog, bridge, []);
      if (!Array.isArray(rows)) throw new Error('Missing owned rows');
      Reflect.apply(navigate, bridge, [0, 128]);
      Reflect.apply(select, bridge, [rows.map((row) => Reflect.get(row, 'locationKey'))]);
    });
  } else {
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing viewport');
      surface.focus();
      const mac = /Mac/u.test(navigator.platform);
      surface.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          code: 'KeyA',
          metaKey: mac,
          ctrlKey: !mac,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
  }
}

async function sourceSnapshot() {
  const raw = await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = (name: string): unknown => {
      const method = Reflect.get(bridge ?? {}, name);
      if (typeof method !== 'function') throw new Error(`Missing ${name}`);
      return Reflect.apply(method, bridge, []);
    };
    const selection = read('getSelection');
    const rows = read('getBrowseAssets');
    if (!selection || typeof selection !== 'object') throw new Error('Missing selection');
    return {
      ids: Reflect.get(selection, 'selectedLocationKeys'),
      residentCount: Array.isArray(rows) ? rows.length : -1,
      query: read('getSourceQueryContext'),
    };
  });
  return Schema.decodeUnknownSync(
    Schema.Struct({
      ids: Schema.Array(Schema.UUID),
      residentCount: Schema.Number,
      query: Schema.NullOr(SourceQuerySchema),
    }),
  )(raw);
}

describe('complete source selection append', () => {
  for (const [kind, total] of [
    ['library', 300],
    ['query', 5_001],
  ] as const) {
    it(`adds ${total} ${kind} identities beyond the resident page and preserves selection across undo, redo and reopening`, async () => {
      await browser.url('/');
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('Sélection complète');
      await $('[data-testid="board-save-name"]').click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      const openTestId = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
      await $('[data-testid="board-close"]').click();
      await seedSources(kind, total);
      const before = await sourceSnapshot();
      expect(before.ids).toHaveLength(total);
      expect(before.residentCount).toBeGreaterThan(0);
      expect(before.residentCount).toBeLessThan(total);
      await $('[data-testid^="board-add-"]').waitForEnabled();
      await expect($('[data-testid^="board-add-"]')).toHaveAttribute(
        'aria-label',
        `Ajouter ${total} images à Sélection complète`,
      );
      await $('[data-testid^="board-add-"]').click();
      await expect($('[data-testid="board-node-count"]')).toHaveText(`${total} éléments`);
      const request = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBoardLastRequest');
        if (typeof read !== 'function') throw new Error('Missing request proof');
        return Reflect.apply(read, bridge, []);
      });
      const { command } = Schema.decodeUnknownSync(BoardOperationPayloadSchema)(request);
      if (typeof command !== 'object' || !('AppendSourceSelection' in command))
        throw new Error('Expected a source selection append');
      const source = command.AppendSourceSelection.source;
      expect(source.kind).toBe(kind);
      expect(source.kind === 'query' ? source.itemIds : source.locationIds).toEqual(before.ids);
      if (source.kind === 'query') {
        expect(source.queryId).toBe(before.query?.queryId);
        expect(source.expectedRevision).toBe(before.query?.revision);
      }
      await $('[data-testid="board-undo"]').click();
      await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
      await $('[data-testid="board-redo"]').click();
      await expect($('[data-testid="board-node-count"]')).toHaveText(`${total} éléments`);
      await $('[data-testid="board-close"]').click();
      expect((await sourceSnapshot()).ids).toEqual(before.ids);
      await $(`[data-testid="${openTestId}"]`).click();
      await expect($('[data-testid="board-node-count"]')).toHaveText(`${total} éléments`);
    });
  }
});
