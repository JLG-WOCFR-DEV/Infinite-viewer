import { exerciseSourceFileActions } from '../../source-file-action-support';
import { expect } from '@wdio/globals';
import { showBalancedChrome, chooseViewerOption } from '../../viewer-ui-support';
import { resolve } from 'node:path';
import { mkdir } from 'node:fs/promises';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { exerciseSourceSearchReturn } from '../../source-search-support';

const screenshotDirectory = resolve(
  import.meta.dirname,
  '../../artifacts/browser/screenshots/source-controls',
);

const FIRST = '89000000-0000-4000-8000-000000000001';
const SECOND = '89000000-0000-4000-8000-000000000002';
const THIRD = '89000000-0000-4000-8000-000000000003';

async function configureSources(existing: boolean): Promise<void> {
  await browser.execute(
    ({ first, second, third, hydrateExisting }) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const hydrate = Reflect.get(bridge ?? {}, 'hydrateLibrary');
      const choose = Reflect.get(bridge ?? {}, 'setSourceFolderSelection');
      if (typeof choose !== 'function' || typeof hydrate !== 'function')
        throw new Error('Missing source controls bridge');
      const library = (rootId: string, name: string, index: number) => ({
        rootId,
        rootPath: name,
        total: 1,
        offset: 0,
        assets: [
          {
            rootId,
            assetId: `${first.slice(0, 8)}-0000-4000-8000-00000000001${index}`,
            locationKey: `${first.slice(0, 8)}-0000-4000-8000-00000000002${index}`,
            layoutIndex: 0,
            relativePath: `${name}.png`,
            fileName: `${name}.png`,
            mediaType: 'image/png',
            width: 1200,
            height: 800,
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
          },
        ],
      });
      const roots = [library(first, 'Alpha', 1), library(second, 'Beta', 2), library(third, 'Gamma', 3)];
      if (hydrateExisting) Reflect.apply(hydrate, bridge, [roots[0]]);
      Reflect.apply(choose, bridge, [hydrateExisting ? roots.slice(1) : roots]);
    },
    { first: FIRST, second: SECOND, third: THIRD, hydrateExisting: existing },
  );
}

async function removeSource(rootId: string, active: boolean): Promise<void> {
  const trigger = $(`[data-testid="${active ? 'source-scan-options' : `source-options-${rootId}`}" ]`);
  await trigger.waitForEnabled();
  await trigger.click();
  const remove = $(`[data-testid="source-remove-${rootId}"]`);
  await remove.waitForDisplayed();
  await remove.click();
  await $(`[data-testid="library-source-${rootId}"]`).waitForExist({ reverse: true });
}

describe('source management controls', () => {
  before(async () => {
    await mkdir(screenshotDirectory, { recursive: true });
  });
  beforeEach(async () => {
    await browser.url('/');
    await browser.execute(() => localStorage.removeItem('infinite-viewer.ui-preferences.v1'));
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
  });

  it('refreshes aggregate Photo after trash and restore and shows a file action failure', async () => {
    await configureSources(false);
    await $('[data-testid="library-add-folder"]').click();
    await $('[data-testid="library-total"]').waitUntil(
      async () => (await $('[data-testid="library-total"]').getText()) === '3',
    );
    await exerciseSourceFileActions(true);
  });

  it('searches outside the active source filter and returns to the original grid selection', async () => {
    await configureSources(false);
    await $('[data-testid="library-add-folder"]').click();
    await exerciseSourceSearchReturn();
  });

  it('opens the chosen sources together and preserves their real identities across Photo, classification and theme changes', async () => {
    await configureSources(false);
    await $('[data-testid="library-add-folder"]').click();
    await $('[data-testid="library-all-sources"]').waitForEnabled();
    await $('[data-testid="library-all-sources"]').click();
    await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
    await browser.waitUntil(() =>
      browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const assets = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
        return Array.isArray(assets) && assets.length === 3;
      }),
    );
    const result = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const assets = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const select = Reflect.get(bridge ?? {}, 'selectLocation');
      if (typeof assets !== 'function' || typeof context !== 'function' || typeof select !== 'function')
        throw new Error('Missing query controls');
      const rows = Reflect.apply(assets, bridge, []);
      const query = Reflect.apply(context, bridge, []);
      if (!Array.isArray(rows)) throw new Error('Missing query rows');
      Reflect.apply(select, bridge, [Reflect.get(rows[0] ?? {}, 'displayItemId')]);
      return { query, assets: rows };
    });
    const proof = decodeSourceQueryView(result);
    expect(proof.query.sourceIds).toEqual([FIRST, SECOND, THIRD]);
    expect(proof.assets.map((asset) => asset.rootId)).toEqual([FIRST, SECOND, THIRD]);
    expect(
      proof.assets.every(
        (asset: { rootId: string; locationKey: string; displayItemId: string }) =>
          asset.rootId !== proof.query.queryId && asset.locationKey !== asset.displayItemId,
      ),
    ).toBe(true);
    await $('[data-testid="library-all-sources"]').click();
    const repeated = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const selection = Reflect.get(bridge ?? {}, 'getSelection');
      if (typeof context !== 'function' || typeof selection !== 'function')
        throw new Error('Missing query proof');
      return { context: Reflect.apply(context, bridge, []), selection: Reflect.apply(selection, bridge, []) };
    });
    expect(Reflect.get(repeated.context ?? {}, 'queryId')).toBe(proof.query.queryId);
    expect(Reflect.get(repeated.selection ?? {}, 'selectedLocationKey')).toBe(proof.assets[0]!.displayItemId);
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    await $('[data-testid="focus-navigate-next"]').click();
    await browser.waitUntil(() =>
      browser.execute((expected) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selection = Reflect.get(bridge ?? {}, 'getSelection');
        return (
          typeof selection === 'function' &&
          Reflect.get(Reflect.apply(selection, bridge, []) ?? {}, 'selectedLocationKey') === expected
        );
      }, proof.assets[1]!.displayItemId),
    );
    await $('[data-testid="inspector-favorite"]').click();
    await browser.waitUntil(() =>
      browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const assets = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
        return (
          Array.isArray(assets) &&
          assets.some(
            (asset: { fileName: string; favorite: boolean }) =>
              asset.fileName === 'Beta.png' && asset.favorite,
          )
        );
      }),
    );
    await $('[data-testid="photo-return"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
    await chooseViewerOption('theme-toggle');
    await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
    await browser.saveScreenshot(resolve(screenshotDirectory, 'aggregate-view.png'));
    await chooseViewerOption('theme-toggle');
    await removeSource(SECOND, false);
    await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
    await browser.waitUntil(() =>
      browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const assets = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
        return Array.isArray(assets) && assets.length === 2;
      }),
    );
  });

  it('opens a selected batch together and aligns every source row with its options', async () => {
    await configureSources(false);
    await $('[data-testid="library-add-folder"]').click();
    await Promise.all(
      [FIRST, SECOND, THIRD].map((id) => expect($(`[data-testid="library-source-${id}"]`)).toBeDisplayed()),
    );
    await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
    await expect($('[data-testid="library-total"]')).toHaveText('3');
    await expect($('[data-testid="library-add-folder"]')).toBeEnabled();
    await expect($('[data-testid="library-add-folder"]')).toHaveText('Ajouter des dossiers');
    const rowsAligned = await browser.execute(
      ({ first, second, third }) =>
        [first, second, third].every((id) => {
          const row = document.querySelector(`[data-testid="library-source-${id}"]`);
          const options = document.querySelector(`[data-testid="source-options-${id}"]`);
          if (!row || !options) return false;
          const a = row.getBoundingClientRect();
          const b = options.getBoundingClientRect();
          return Math.abs((a.top + a.bottom) / 2 - (b.top + b.bottom) / 2) <= 1 && b.left >= a.right;
        }),
      { first: FIRST, second: SECOND, third: THIRD },
    );
    expect(rowsAligned).toBe(true);
    await $(`[data-testid="source-options-${SECOND}"]`).click();
    await $(`[data-testid="source-menu-${SECOND}"]`).waitForDisplayed();
    await browser.saveScreenshot(resolve(screenshotDirectory, 'source-menu.png'));
  });

  it('keeps the current browse context while another batch is indexed and removes an inactive source', async () => {
    await configureSources(true);
    await expect($(`[data-testid="library-source-${FIRST}"]`)).toHaveAttribute('aria-current', 'page');
    await $('[data-testid="library-add-folder"]').click();
    await expect($(`[data-testid="library-source-${THIRD}"]`)).toBeDisplayed();
    await expect($('[data-testid="library-add-folder"]')).toBeEnabled();
    await expect($(`[data-testid="library-source-${FIRST}"]`)).toHaveAttribute('aria-current', 'page');
    await removeSource(SECOND, false);
    await expect($(`[data-testid="library-source-${FIRST}"]`)).toHaveAttribute('aria-current', 'page');
    await expect($(`[data-testid="library-source-${THIRD}"]`)).toBeDisplayed();
  });

  it('clears the active source view without resurrecting its retained catalogue history', async () => {
    await configureSources(true);
    await expect($('[data-testid="source-scan-options"]')).toBeDisplayed();
    await removeSource(FIRST, true);
    await expect($('[data-empty-kind="home"]')).toBeDisplayed();
    const selection = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSelection');
      if (typeof read !== 'function') throw new Error('Missing selection bridge');
      return Reflect.apply(read, bridge, []);
    });
    expect(Reflect.get(selection ?? {}, 'selectedLocationKeys')).toEqual([]);
  });

  it('returns to idle when the native chooser is cancelled', async () => {
    await $('[data-testid="library-add-folder"]').click();
    await expect($('[data-testid="library-add-folder"]')).toBeEnabled();
    await expect($('[data-empty-kind="home"]')).toBeDisplayed();
  });
});
