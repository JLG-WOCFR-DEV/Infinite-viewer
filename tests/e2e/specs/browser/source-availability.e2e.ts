import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('chosen-source availability', () => {
  it('refreshes unavailable sources on foreground return and restores them from the visible retry control without replacing the query', async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const choose = Reflect.get(bridge ?? {}, 'setSourceFolderSelection');
      if (typeof choose !== 'function') throw new Error('Missing source picker fixture');
      // oxlint-disable-next-line unicorn/consistent-function-scoping -- WebDriver serializes this callback without its outer scope.
      const id = (value: number) => `81000000-0000-4000-8000-${String(value).padStart(12, '0')}`;
      Reflect.apply(choose, bridge, [
        [1, 2].map((index) => ({
          rootId: id(index),
          rootPath: `Source ${index}`,
          total: 1,
          offset: 0,
          assets: [
            {
              rootId: id(index),
              assetId: id(index + 10),
              locationKey: id(index + 20),
              layoutIndex: 0,
              relativePath: 'image.png',
              fileName: 'image.png',
              mediaType: 'image/png',
              width: 8,
              height: 8,
              rating: 4,
              favorite: true,
              label: 'yellow',
              missing: false,
              geometryRevision: 0,
              quarterTurns: 0,
              straightenDegrees: 0,
              crop: null,
              previewCachePath: null,
              canvasRect: null,
            },
          ],
        })),
      ]);
    });
    await $('[data-testid="library-add-folder"]').click();
    await browser.waitUntil(() =>
      browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
        const rows = typeof read === 'function' ? Reflect.apply(read, bridge, []) : null;
        return Array.isArray(rows) && rows.length === 2;
      }),
    );
    const before = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const query = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const rows = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const availability = Reflect.get(bridge ?? {}, 'setSourceAvailability');
      if (typeof query !== 'function' || typeof rows !== 'function' || typeof availability !== 'function')
        throw new Error('Missing availability fixture');
      const snapshot = { query: Reflect.apply(query, bridge, []), rows: Reflect.apply(rows, bridge, []) };
      Reflect.apply(availability, bridge, ['81000000-0000-4000-8000-000000000001', false]);
      window.dispatchEvent(new Event('focus'));
      return snapshot;
    });
    const source = $('[data-testid="library-source-81000000-0000-4000-8000-000000000001"]');
    await expect(source).toBeDisabled();
    await expect(source).toHaveText(expect.stringContaining('Indisponible'));
    await expect(source).toHaveAttribute('aria-label', expect.stringContaining('indisponible'));
    await expect($('[data-testid="library-source-81000000-0000-4000-8000-000000000002"]')).toBeEnabled();
    await expect($('[data-testid="source-list-retry"]')).toHaveText('Vérifier les dossiers');
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const availability = Reflect.get(bridge ?? {}, 'setSourceAvailability');
      if (typeof availability !== 'function') throw new Error('Missing availability fixture');
      Reflect.apply(availability, bridge, ['81000000-0000-4000-8000-000000000001', true]);
    });
    await $('[data-testid="source-list-retry"]').click();
    await expect(source).toBeEnabled();
    await expect($('[data-testid="source-list-retry"]')).not.toExist();
    const after = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const query = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const rows = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      if (typeof query !== 'function' || typeof rows !== 'function')
        throw new Error('Missing preserved query');
      return { query: Reflect.apply(query, bridge, []), rows: Reflect.apply(rows, bridge, []) };
    });
    expect(after).toEqual(before);
  });
});
