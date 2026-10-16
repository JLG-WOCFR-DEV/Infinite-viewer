import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';

import {
  expectSourceScopeSelection,
  openSourceScanMenu,
  toggleSourceScanScope,
} from '../../source-scan-support';
import { chooseViewerOption, expandBrowseFilters, showBalancedChrome } from '../../viewer-ui-support';

const ROOT = '88000000-0000-4000-8000-000000000001';
const SECOND = '88000000-0000-4000-8000-000000000002';
const SELECTED = '88000000-0000-4000-8000-000000000021';

describe('source scan scope', () => {
  beforeEach(async () => {
    await browser.url('/');
    await browser.execute(() => localStorage.removeItem('infinite-viewer.ui-preferences.v1'));
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await browser.execute(
      ({ rootId, second, selected }) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new Error('Missing library bridge');
        const hydrate = Reflect.get(bridge, 'hydrateLibrary');
        const recent = Reflect.get(bridge, 'installRecentLibraries');
        const select = Reflect.get(bridge, 'selectLocation');
        if (typeof hydrate !== 'function' || typeof recent !== 'function' || typeof select !== 'function')
          throw new Error('Incomplete library bridge');
        const asset = (index: number) => ({
          rootId,
          assetId: `88000000-0000-4000-8000-00000000001${index}`,
          locationKey: `88000000-0000-4000-8000-00000000002${index}`,
          layoutIndex: index,
          relativePath: index === 2 ? 'nested/child.png' : `top-${index}.png`,
          fileName: index === 2 ? 'child.png' : `top-${index}.png`,
          mediaType: 'image/png',
          width: 1200,
          height: 800,
          rating: index * 2 + 1,
          favorite: index > 0,
          label: null,
          missing: false,
          geometryRevision: 0,
          quarterTurns: 0,
          straightenDegrees: 0,
          crop: null,
          previewCachePath: null,
          canvasRect: null,
        });
        const library = {
          rootId,
          rootPath: 'scope-source',
          total: 2,
          offset: 0,
          assets: [asset(0), asset(1)],
          unscannedDescendants: [asset(2)],
        };
        Reflect.apply(hydrate, bridge, [library]);
        Reflect.apply(recent, bridge, [
          [library, { rootId: second, rootPath: 'second-source', total: 0, offset: 0, assets: [] }],
        ]);
        Reflect.apply(select, bridge, [selected]);
      },
      { rootId: ROOT, second: SECOND, selected: SELECTED },
    );
    await expect($('[data-testid="inspector-name"]')).toHaveText('top-1.png');
  });

  it('analyses descendants while preserving selection, and retains indexed images when returning to direct scope', async () => {
    await toggleSourceScanScope(false);
    await expectSourceScopeSelection('top-1.png', SELECTED, 3);
    await openSourceScanMenu(true);
    await expect($('[data-testid="source-scan-menu"]')).toHaveText(/Les images déjà indexées restent/u);
    await toggleSourceScanScope(true);
    await expectSourceScopeSelection('top-1.png', SELECTED, 3);
    await openSourceScanMenu(false);
  });

  it('keeps scan settings available for a verified active root outside the chosen aggregate sources', async () => {
    await browser.execute((rootId) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const recent = Reflect.get(bridge ?? {}, 'installRecentLibraries');
      if (typeof recent !== 'function') throw new Error('Missing recent library controls');
      Reflect.apply(recent, bridge, [
        [{ rootId, rootPath: 'other-choice', total: 0, offset: 0, assets: [] }],
      ]);
    }, SECOND);
    await expect($(`[data-testid="library-source-${ROOT}"]`)).toHaveAttribute('aria-current', 'page');
    await openSourceScanMenu(false);
    await expect($(`[data-testid="source-remove-${ROOT}"]`)).not.toExist();
    await expect($('[data-testid="source-scan-recursive"]')).toBeEnabled();
  });

  it('keeps source preferences independent and restores the selected source setting', async () => {
    await toggleSourceScanScope(false);
    await expectSourceScopeSelection('top-1.png', SELECTED, 3);
    await browser.keys('Escape');
    await $(`[data-testid="library-source-${SECOND}"]`).click();
    await openSourceScanMenu(false);
    await browser.keys('Escape');
    await $(`[data-testid="library-source-${ROOT}"]`).click();
    await openSourceScanMenu(true);
    await mkdir('./artifacts/browser/screenshots', { recursive: true });
    await browser.saveScreenshot('./artifacts/browser/screenshots/source-scan-dark.png');
    await browser.keys('Escape');
    await chooseViewerOption('theme-toggle');
    await openSourceScanMenu(true);
    await browser.saveScreenshot('./artifacts/browser/screenshots/source-scan-light.png');
    await browser.keys('Escape');
    await expect($('[data-testid="source-scan-options"]')).toBeFocused();
  });

  it('preserves the favourite filter and rating sort while descendants enter the catalogue', async () => {
    await expandBrowseFilters();
    await $('[data-testid="browse-sort-rating"]').click();
    await $('[data-testid="filter-favorite"]').click();
    await expectSourceScopeSelection('top-1.png', SELECTED, 1);
    await toggleSourceScanScope(false);
    await expectSourceScopeSelection('top-1.png', SELECTED, 2);
    await expect($('[data-testid="filter-favorite"]')).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute('aria-pressed', 'true');
    const order = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      if (typeof read !== 'function') throw new Error('Missing browse bridge');
      const assets = Reflect.apply(read, bridge, []);
      if (!Array.isArray(assets)) throw new Error('Malformed browse window');
      return assets.map((asset) => Reflect.get(asset ?? {}, 'fileName'));
    });
    expect(order).toEqual(['child.png', 'top-1.png']);
    await toggleSourceScanScope(true);
    await expectSourceScopeSelection('top-1.png', SELECTED, 2);
    await expect($('[data-testid="filter-favorite"]')).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute('aria-pressed', 'true');
  });
});
