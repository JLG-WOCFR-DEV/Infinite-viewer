import { AxeBuilder } from '@axe-core/webdriverio';
import { expect } from '@wdio/globals';

import {
  chooseViewerOption,
  expandBrowseFilters,
  pressPrimaryKey,
  showBalancedChrome,
} from '../../viewer-ui-support';

async function waitForLibraryRefreshStart(): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const getActiveLibraryReadCount =
          bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getActiveLibraryReadCount') : null;
        if (typeof getActiveLibraryReadCount !== 'function') {
          throw new TypeError('Missing active library read bridge');
        }
        return Number(Reflect.apply(getActiveLibraryReadCount, bridge, [])) >= 2;
      }),
    {
      timeout: 2_000,
      interval: 10,
      timeoutMsg: 'The synthetic post-rename library refresh did not start',
    },
  );
}

async function readLibrarySelection(): Promise<{
  selectedLocationKey: string | null;
  selectedLocationKeys: string[];
}> {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const getSelection = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getSelection') : null;
    if (typeof getSelection !== 'function') throw new TypeError('Missing selection bridge');
    const value = Reflect.apply(getSelection, bridge, []);
    if (!value || typeof value !== 'object') throw new TypeError('Selection bridge returned no object');
    const selectedLocationKey = Reflect.get(value, 'selectedLocationKey');
    const selectedLocationKeys = Reflect.get(value, 'selectedLocationKeys');
    return {
      selectedLocationKey: typeof selectedLocationKey === 'string' ? selectedLocationKey : null,
      selectedLocationKeys: Array.isArray(selectedLocationKeys)
        ? selectedLocationKeys.filter((key) => typeof key === 'string')
        : [],
    };
  });
}

async function readBrowseWindow(): Promise<Array<{ fileName: string; locationKey: string }>> {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const getBrowseAssets =
      bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getBrowseAssets') : null;
    if (typeof getBrowseAssets !== 'function') throw new TypeError('Missing browse asset bridge');
    const assets = Reflect.apply(getBrowseAssets, bridge, []);
    if (!Array.isArray(assets)) throw new TypeError('Browse asset bridge returned no array');
    return assets.map((asset) => {
      if (!asset || typeof asset !== 'object') throw new TypeError('Browse asset is not an object');
      const fileName = Reflect.get(asset, 'fileName');
      const locationKey = Reflect.get(asset, 'locationKey');
      return {
        fileName: typeof fileName === 'string' ? fileName : '',
        locationKey: typeof locationKey === 'string' ? locationKey : '',
      };
    });
  });
}

function makeLibraryAsset(rootId: string, suffix: string) {
  return {
    assetId: `10000000-0000-4000-8000-0000000001${suffix}`,
    locationKey: `10000000-0000-4000-8000-0000000002${suffix}`,
    layoutIndex: 0,
    rootId,
    relativePath: `image-${suffix}.png`,
    fileName: `image-${suffix}.png`,
    mediaType: 'image/png',
    width: 1_200,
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
  };
}

describe('Infinite Viewer browser shell', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await browser.execute(() => {
      localStorage.removeItem('infinite-viewer.ui-preferences.v1');
      localStorage.removeItem('infinite-viewer.interface-mode');
    });
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });

  it('renders the stable application landmarks', async () => {
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-sidebar"]')).toExist();
    await expect($('[data-testid="atlas-viewport"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-empty-open-samples"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-inspector"]')).toExist();
    await expect($('[data-testid="atlas-inspector"]')).not.toBeDisplayed();
    await expect($('[data-testid="atlas-status"]')).not.toBeDisplayed();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-interface"]').click();
    await expect($('[data-testid="preferences-preset-minimal"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="preferences-preset-balanced"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-inspector"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-status"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();
  });

  it('explains legacy shortcut conflicts and repairs one without erasing other custom keys', async () => {
    await browser.execute(() => {
      localStorage.setItem(
        'infinite-viewer.ui-preferences.v1',
        JSON.stringify({
          shortcutBindings: { enterFocus: 'v', zoomIn: 'f' },
        }),
      );
    });
    await browser.url('/');
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-shortcuts"]').click();
    await expect($('[data-testid="shortcut-enterFocus"]')).toHaveText('V');
    await expect($('[data-testid="shortcut-zoomIn"]')).toHaveText('F');
    await expect($('[data-testid="shortcut-binding-issues"]')).toHaveText(
      expect.stringContaining('conservés mais désactivés'),
    );
    await $('[data-testid="shortcut-zoomIn"]').click();
    await browser.keys(']');
    await expect($('[data-testid="shortcut-zoomIn"]')).toHaveText(']');
    await expect($('[data-testid="shortcut-binding-issues"]')).not.toExist();
    await expect($('[data-testid="shortcut-enterFocus"]')).toHaveText('V');
    const version = await browser.execute(() => {
      const stored: unknown = JSON.parse(localStorage.getItem('infinite-viewer.ui-preferences.v1') ?? '{}');
      return stored && typeof stored === 'object' ? Reflect.get(stored, 'shortcutBindingsVersion') : null;
    });
    expect(version).toBe(2);
    await $('[data-testid="preferences-done"]').click();
    await browser.url('/');
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-shortcuts"]').click();
    await expect($('[data-testid="shortcut-enterFocus"]')).toHaveText('V');
    await expect($('[data-testid="shortcut-zoomIn"]')).toHaveText(']');
  });

  it('advertises native folder batches and direct image opening', async () => {
    const target = $('[data-testid="atlas-library-drop-target"]');
    await expect(target).toBeDisplayed();
    await expect(target).toHaveAttribute('data-drop-hover', 'false');
    await expect(target).toHaveText(expect.stringContaining('Déposez des dossiers d’images'));
    await expect(target.$('input[type="file"]')).not.toExist();
  });

  it('lists recent folders on an empty home without restoring a library', async () => {
    await showBalancedChrome();
    const rootId = '12000000-0000-4000-8000-000000000001';
    const recentLibrary = {
      rootId,
      rootPath: 'Sélection récente',
      total: 1,
      offset: 0,
      assets: [makeLibraryAsset(rootId, '11')],
    };
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute((library) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
      const installRecentLibraries = Reflect.get(bridge, 'installRecentLibraries');
      if (typeof installRecentLibraries !== 'function') {
        throw new TypeError('Missing recent library E2E bridge');
      }
      Reflect.apply(installRecentLibraries, bridge, [[library]]);
    }, recentLibrary);

    await expect($('[data-testid="atlas-empty-open-folder"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-empty-open-samples"]')).toBeDisplayed();
    const source = $(`[data-testid="library-source-${rootId}"]`);
    await expect(source).toBeDisplayed();
    await expect(source).not.toHaveAttribute('aria-current');
    await source.click();
    await expect(source).toHaveAttribute('aria-current', 'page');
    await expect($('[data-testid="atlas-empty-open-folder"]')).not.toBeDisplayed();
    await expect($('[data-testid="inspector-name"]')).toHaveText('image-11.png');
  });

  it('exposes the preview cache budget and restores the 2 GiB default', async () => {
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-storage"]').click();
    await expect($('[data-testid="pref-cache-budget-2048"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="pref-cache-budget-512"]').click();
    await expect($('[data-testid="pref-cache-budget-512"]')).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="pref-cache-budget-2048"]')).toHaveAttribute('aria-pressed', 'false');
    await $('[data-testid="preferences-reset"]').click();
    await expect($('[data-testid="pref-cache-budget-2048"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="preferences-done"]').click();
  });

  it('keeps a scan summary visible in the Minimal profile without the status bar', async () => {
    await expect($('[data-testid="atlas-status"]')).not.toBeDisplayed();
    const rootId = '00000000-0000-4000-8000-000000000041';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/minimal-scan',
        total: 1,
        offset: 0,
        assets: [makeLibraryAsset(rootId, '41')],
        scanSummary: {
          discoveredCount: 2,
          skippedCount: 0,
          removedLocationCount: 0,
          recoveredFromScanId: null,
        },
      },
    );
    await expect($('[data-testid="atlas-status"]')).not.toBeDisplayed();
    await expect($('[data-testid="atlas-context-status"]')).toBeDisplayed();
    await expect($('[data-testid="library-scan-summary"]')).toBeDisplayed();
    await expect($('[data-testid="library-scan-summary"]')).toHaveText('2 indexées');
  });

  it('shows a compact scan summary after a completed library hydrate', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000001';
    const assetId = '00000000-0000-4000-8000-000000000002';
    const locationKey = '00000000-0000-4000-8000-000000000003';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/library',
        total: 1,
        offset: 0,
        assets: [
          {
            assetId,
            locationKey,
            layoutIndex: 0,
            rootId,
            relativePath: 'horizon.png',
            fileName: 'horizon.png',
            mediaType: 'image/png',
            width: 1_200,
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
          },
        ],
        scanSummary: {
          discoveredCount: 3,
          skippedCount: 1,
          removedLocationCount: 2,
          recoveredFromScanId: '00000000-0000-4000-8000-000000000099',
        },
      },
    );
    const summary = $('[data-testid="library-scan-summary"]');
    await expect(summary).toBeDisplayed();
    await expect(summary).toHaveText('3 indexées · 1 ignorée · 2 disparues · reprise');
  });

  it('switches between recent libraries from the quiet source rail', async () => {
    await showBalancedChrome();
    const firstRootId = '10000000-0000-4000-8000-000000000001';
    const secondRootId = '10000000-0000-4000-8000-000000000002';
    const firstLibrary = {
      rootId: firstRootId,
      rootPath: 'Sélection A',
      total: 1,
      offset: 0,
      assets: [makeLibraryAsset(firstRootId, '01')],
    };
    const secondLibrary = {
      rootId: secondRootId,
      rootPath: 'Sélection B',
      total: 1,
      offset: 0,
      assets: [makeLibraryAsset(secondRootId, '02')],
    };
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (libraries) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const installRecentLibraries = Reflect.get(bridge, 'installRecentLibraries');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof installRecentLibraries !== 'function' || typeof hydrateLibrary !== 'function') {
          throw new TypeError('Missing recent library E2E bridge');
        }
        Reflect.apply(installRecentLibraries, bridge, [libraries]);
        Reflect.apply(hydrateLibrary, bridge, [libraries[0]]);
      },
      [firstLibrary, secondLibrary],
    );

    const firstSource = $(`[data-testid="library-source-${firstRootId}"]`);
    const secondSource = $(`[data-testid="library-source-${secondRootId}"]`);
    await expect(firstSource).toHaveAttribute('aria-current', 'page');
    await expect(secondSource).toBeDisplayed();
    await secondSource.click();
    await expect(secondSource).toHaveAttribute('aria-current', 'page');
    await expect(firstSource).not.toHaveAttribute('aria-current');
    await expect($('[data-testid="inspector-name"]')).toHaveText('image-02.png');
  });

  it('creates, browses, updates and deletes a persistent manual collection', async () => {
    await showBalancedChrome();
    const rootId = '21000000-0000-4000-8000-000000000001';
    const assets = ['31', '32', '33'].map((suffix, layoutIndex) => ({
      ...makeLibraryAsset(rootId, suffix),
      layoutIndex,
    }));
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const hydrateLibrary =
          bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'hydrateLibrary') : null;
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing library bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: 'Collections',
        total: assets.length,
        offset: 0,
        assets,
      },
    );
    await browser.execute((locationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing selection bridge');
      Reflect.apply(selectLocation, bridge, [locationKey, 'toggle']);
    }, assets[1]?.locationKey);

    await $('[data-testid="collection-create"]').click();
    await $('[data-testid="collection-name-input"]').setValue('Portfolio');
    await $('button[aria-label="Créer la collection"]').click();

    const collection = $('button*=Portfolio');
    await collection.waitForDisplayed();
    await expect(collection).toHaveAttribute('aria-current', 'page');
    await expect(collection).toHaveText(expect.stringContaining('2'));
    await expect($('[data-testid="library-total"]')).toHaveText('2');

    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 2');
    await $('[data-testid="active-image-next"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 2');
    await $('[data-testid="active-image-previous"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('1 / 2');
    await $('[data-testid="active-image-previous"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('1 / 2');
    await browser.keys('Escape');

    await $('[data-testid="collection-all-images"]').click();
    await expect($('[data-testid="library-total"]')).toHaveText('3');
    await browser.execute((locationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing selection bridge');
      Reflect.apply(selectLocation, bridge, [locationKey]);
    }, assets[2]?.locationKey);

    const collectionTestId = await collection.getAttribute('data-testid');
    if (!collectionTestId?.startsWith('collection-')) throw new TypeError('Missing collection identity');
    const collectionId = collectionTestId.slice('collection-'.length);
    await $(`[data-testid="collection-membership-${collectionId}"]`).click();
    await expect(collection).toHaveText(expect.stringContaining('3'));
    await collection.click();
    await expect($('[data-testid="library-total"]')).toHaveText('3');

    await $(`[data-testid="collection-membership-${collectionId}"]`).click();
    await expect($('[data-testid="library-total"]')).toHaveText('2');
    await expect(collection).toHaveText(expect.stringContaining('2'));

    await $('[data-testid="collection-delete"]').click();
    await $('[data-testid="collection-delete-confirm"]').click();
    await collection.waitForExist({ reverse: true });
    await expect($('[data-testid="collection-all-images"]')).toHaveAttribute('aria-current', 'page');
  });

  it('shows an empty inspector note until an image is selected', async () => {
    await showBalancedChrome();
    await expect($('[data-testid="inspector-note-empty"]')).toBeDisplayed();
    await expect($('[data-testid="inspector-note-empty"]')).toHaveText(
      'Sélectionnez une image pour écrire une note.',
    );
  });

  it('edits an inspector note from the keyboard and keeps it after blur', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000001';
    const assetId = '00000000-0000-4000-8000-000000000002';
    const locationKey = '00000000-0000-4000-8000-000000000003';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/library',
        total: 1,
        offset: 0,
        assets: [
          {
            assetId,
            locationKey,
            layoutIndex: 0,
            rootId,
            relativePath: 'horizon.png',
            fileName: 'horizon.png',
            mediaType: 'image/png',
            width: 1_200,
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
          },
        ],
      },
    );
    const field = $('[data-testid="inspector-note"]');
    await expect(field).toBeDisplayed();
    await field.click();
    await field.setValue('Café d’été');
    await browser.keys(['Control', 'Enter']);
    await $('[data-testid="inspector-name"]').click();
    await expect(field).toHaveValue('Café d’été');
    await expect($('[data-testid="inspector-note-error"]')).not.toExist();
  });

  it('classifies the focused viewport selection from the keyboard', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000001';
    const assetId = '00000000-0000-4000-8000-000000000002';
    const locationKey = '00000000-0000-4000-8000-000000000003';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/library',
        total: 1,
        offset: 0,
        assets: [
          {
            assetId,
            locationKey,
            layoutIndex: 0,
            rootId,
            relativePath: 'horizon.png',
            fileName: 'horizon.png',
            mediaType: 'image/png',
            width: 1_200,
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
          },
        ],
      },
    );
    await expect($('[data-testid="inspector-name"]')).toHaveText('horizon.png');
    await expect($('[data-testid="inspector-rating-5"]')).toBeDisplayed();
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      surface.focus();
    });
    await browser.keys('5');
    await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      const editor = document.createElement('div');
      editor.contentEditable = 'true';
      editor.dataset['testid'] = 'nested-shortcut-editor';
      const nestedTarget = document.createElement('span');
      nestedTarget.tabIndex = 0;
      editor.append(nestedTarget);
      surface.append(editor);
      nestedTarget.focus();
    });
    await browser.keys('0');
    await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.execute(() => {
      document.querySelector('[data-testid="nested-shortcut-editor"]')?.remove();
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      surface.focus();
    });
    await browser.keys('f');
    await expect($('[data-testid="inspector-favorite"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('6');
    await expect($('[data-testid="inspector-label-red"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('9');
    await expect($('[data-testid="inspector-label-blue"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('9');
    await expect($('[data-testid="inspector-label-blue"]')).toHaveAttribute('aria-pressed', 'false');
    await browser.keys('0');
    await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'false');
  });

  it('opens and cancels a free crop from the extracted geometry controls', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000021';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/geometry-library',
        total: 1,
        offset: 0,
        assets: [
          {
            assetId: 'asset-geometry',
            locationKey: '00000000-0000-4000-8000-000000000022',
            layoutIndex: 0,
            rootId,
            relativePath: 'geometry.png',
            fileName: 'geometry.png',
            mediaType: 'image/png',
            width: 1_200,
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
          },
        ],
      },
    );

    await expect($('[data-testid="geometry-controls"]')).toBeDisplayed();
    await expect($('[data-testid="inspector-rotation-value"]')).toHaveText('0°');
    await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();
    const freeCrop = $('[data-testid="geometry-crop-free"]');
    await freeCrop.scrollIntoView({ block: 'center' });
    await browser.execute(() => {
      const control = document.querySelector('[data-testid="geometry-crop-free"]');
      if (!(control instanceof HTMLButtonElement)) throw new TypeError('Missing free crop control');
      control.focus();
    });
    await browser.keys('Enter');
    await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
    await browser.execute(() => {
      const control = document.querySelector('[data-testid="geometry-crop-cancel"]');
      if (!(control instanceof HTMLButtonElement)) throw new TypeError('Missing crop cancel control');
      control.focus();
    });
    await browser.keys('Enter');
    await expect($('[data-testid="geometry-crop-apply"]')).not.toExist();
  });

  it('keeps rotation and editing controls independently customizable', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000031';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/custom-controls-library',
        total: 1,
        offset: 0,
        assets: [
          {
            assetId: '00000000-0000-4000-8000-000000000032',
            locationKey: '00000000-0000-4000-8000-000000000033',
            layoutIndex: 0,
            rootId,
            relativePath: 'custom-controls.png',
            fileName: 'custom-controls.png',
            mediaType: 'image/png',
            width: 1_200,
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
          },
        ],
      },
    );

    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    const editingSwitch = $('[aria-labelledby="pref-editing-label"]');
    const rotationSwitch = $('[aria-labelledby="pref-rotation-label"]');
    await expect(editingSwitch).toHaveAttribute('aria-checked', 'true');
    await expect(rotationSwitch).toHaveAttribute('aria-checked', 'true');

    await editingSwitch.click();
    await expect($('[data-testid="geometry-controls"]')).toExist();
    await expect($('[data-testid="geometry-rotate-left"]')).toExist();
    await expect($('[data-testid="geometry-straighten"]')).not.toExist();
    await expect($('[data-testid="geometry-crop-free"]')).not.toExist();

    await rotationSwitch.click();
    await expect($('[data-testid="geometry-controls"]')).not.toExist();

    await editingSwitch.click();
    await expect($('[data-testid="geometry-controls"]')).toExist();
    await expect($('[data-testid="geometry-rotate-left"]')).not.toExist();
    await expect($('[data-testid="geometry-straighten"]')).toExist();
    await expect($('[data-testid="geometry-crop-free"]')).toExist();

    await rotationSwitch.click();
    await $('[data-testid="preferences-done"]').click();
  });

  it('combines rating, favorite and label filters over the catalog', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000011';
    const classifications = [
      { name: 'a-red-favorite.png', rating: 5, favorite: true, label: 'red' },
      { name: 'b-yellow-favorite.png', rating: 4, favorite: true, label: 'yellow' },
      { name: 'c-red.png', rating: 5, favorite: false, label: 'red' },
      { name: 'd-red-low.png', rating: 2, favorite: true, label: 'red' },
    ] as const;
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/filtered-library',
        total: classifications.length,
        offset: 0,
        assets: classifications.map((classification, index) => ({
          assetId: `asset-${index}`,
          locationKey: `00000000-0000-4000-8000-${String(index + 1).padStart(12, '0')}`,
          layoutIndex: index,
          rootId,
          relativePath: classification.name,
          fileName: classification.name,
          mediaType: 'image/png',
          width: 1_200,
          height: 800,
          rating: classification.rating,
          favorite: classification.favorite,
          label: classification.label,
          missing: false,
          geometryRevision: 0,
          quarterTurns: 0,
          straightenDegrees: 0,
          crop: null,
          previewCachePath: null,
        })),
      },
    );

    await expandBrowseFilters();
    await expect($('[data-testid="filter-result"]')).toHaveText('4/4');
    await $('[data-testid="filter-rating-4"]').click();
    await expect($('[data-testid="library-total"]')).toHaveText('3');
    await expect($('[data-testid="filter-result"]')).toHaveText('3/4');
    await $('[data-testid="filter-favorite"]').click();
    await expect($('[data-testid="library-total"]')).toHaveText('2');
    await $('[data-testid="filter-label-red"]').click();
    await expect($('[data-testid="library-total"]')).toHaveText('1');
    await expect($('[data-testid="inspector-name"]')).toHaveText('a-red-favorite.png');
    await expect($('[data-testid="filter-result"]')).toHaveText('1/4');
    await $('[data-testid="browse-filters-toggle"]').click();
    await expect($('[data-testid="filter-rating-4"]')).not.toBeDisplayed();
    await expect($('[data-testid="filter-result"]')).toHaveText('1/4');
    await expandBrowseFilters();
    await $('[data-testid="filter-clear"]').click();
    await expect($('[data-testid="library-total"]')).toHaveText('4');
    await expect($('[data-testid="filter-result"]')).toHaveText('4/4');
    await expect($('[data-testid="filter-clear"]')).not.toExist();
  });

  it('sorts the catalog by rating without resetting when filters are cleared', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000081';
    const files = [
      { name: 'a-low.png', rating: 1 },
      { name: 'b-high.png', rating: 5 },
      { name: 'c-mid.png', rating: 3 },
    ] as const;
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    const hydrate = async () => {
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object')
            throw new TypeError('Missing Infinite Viewer E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          Reflect.apply(hydrateLibrary, bridge, [payload]);
        },
        {
          rootId,
          rootPath: '/synthetic/sorted-library',
          total: files.length,
          offset: 0,
          assets: files.map((file, index) => ({
            ...makeLibraryAsset(rootId, String(80 + index)),
            relativePath: file.name,
            fileName: file.name,
            rating: file.rating,
          })),
        },
      );
    };
    await hydrate();
    await expect($('[data-testid="browse-folder-all"]')).not.toExist();
    await expandBrowseFilters();
    await expect($('[data-testid="browse-sort-name"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.waitUntil(async () => (await readBrowseWindow())[0]?.fileName === 'a-low.png', {
      timeoutMsg: 'Default name sort did not put a-low.png first',
    });
    await $('[data-testid="browse-sort-rating"]').click();
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute(
      'aria-label',
      expect.stringContaining('décroissant'),
    );
    await browser.waitUntil(async () => (await readBrowseWindow())[0]?.fileName === 'b-high.png', {
      timeoutMsg: 'Rating sort did not put b-high.png first',
    });
    await $('[data-testid="filter-favorite"]').click();
    await $('[data-testid="filter-clear"]').click();
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.waitUntil(async () => (await readBrowseWindow())[0]?.fileName === 'b-high.png', {
      timeoutMsg: 'Clearing filters reset the remembered rating sort',
    });
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await hydrate();
    await expandBrowseFilters();
    await expect($('[data-testid="browse-sort-rating"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.waitUntil(async () => (await readBrowseWindow())[0]?.fileName === 'b-high.png', {
      timeoutMsg: 'Persisted per-source sort did not restore rating order',
    });
    const first = (await readBrowseWindow())[0];
    if (!first?.locationKey) throw new Error('Sorted browse window has no first asset');
    await browser.execute((locationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing selection bridge');
      Reflect.apply(selectLocation, bridge, [locationKey]);
    }, first.locationKey);
    await expect($('[data-testid="inspector-name"]')).toHaveText('b-high.png');
  });

  it('scopes the catalog to a sidebar folder without clearing that scope with filters', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000082';
    const files = [
      { name: 'root.png', path: 'root.png' },
      { name: 'a.png', path: 'travel/a.png' },
      { name: 'b.png', path: 'travel/b.png' },
      { name: 'c.png', path: 'travel/italy/c.png' },
      { name: 'desk.png', path: 'home/desk.png' },
    ] as const;
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/folder-library',
        total: files.length,
        offset: 0,
        assets: files.map((file, index) => ({
          ...makeLibraryAsset(rootId, String(90 + index)),
          relativePath: file.path,
          fileName: file.name,
        })),
      },
    );
    await expect($('[data-testid="browse-folder-all"]')).toHaveAttribute('aria-current', 'page');
    await expect($('[data-testid="browse-folder-item"][data-folder-prefix="travel"]')).toBeDisplayed();
    await expect($('[data-testid="browse-folder-item"][data-folder-prefix="travel/italy"]')).toBeDisplayed();
    await expect($('[data-testid="browse-folder-item"][data-folder-prefix="home"]')).toBeDisplayed();
    await browser.waitUntil(async () => (await readBrowseWindow()).length === 5, {
      timeoutMsg: 'Folder library did not load the unscoped catalog',
    });
    await $('[data-testid="browse-folder-item"][data-folder-prefix="travel"]').click();
    await expect($('[data-testid="browse-folder-item"][data-folder-prefix="travel"]')).toHaveAttribute(
      'aria-current',
      'page',
    );
    await browser.waitUntil(
      async () => {
        const names = (await readBrowseWindow()).map((asset) => asset.fileName);
        return names.length === 3 && names.includes('a.png') && names.includes('c.png');
      },
      { timeoutMsg: 'Travel folder did not keep descendant photos' },
    );
    await $('[data-testid="browse-folder-item"][data-folder-prefix="travel/italy"]').click();
    await browser.waitUntil(
      async () => (await readBrowseWindow()).map((asset) => asset.fileName).join() === 'c.png',
      {
        timeoutMsg: 'Italy folder did not isolate its single photo',
      },
    );
    await expandBrowseFilters();
    await $('[data-testid="filter-favorite"]').click();
    await $('[data-testid="filter-clear"]').click();
    await expect($('[data-testid="browse-folder-item"][data-folder-prefix="travel/italy"]')).toHaveAttribute(
      'aria-current',
      'page',
    );
    await browser.waitUntil(
      async () => (await readBrowseWindow()).map((asset) => asset.fileName).join() === 'c.png',
      {
        timeoutMsg: 'Clearing classification filters reset the folder scope',
      },
    );
    await $('[data-testid="browse-folder-all"]').click();
    await browser.waitUntil(async () => (await readBrowseWindow()).length === 5, {
      timeoutMsg: 'All folders did not restore the unscoped catalog',
    });
  });

  it('explains a filtered-out catalog and clears filters without reimporting', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000071';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/empty-filter',
        total: 1,
        offset: 0,
        assets: [
          {
            ...makeLibraryAsset(rootId, '71'),
            rating: 0,
            favorite: false,
            label: null,
          },
        ],
      },
    );
    await expandBrowseFilters();
    await $('[data-testid="filter-rating-4"]').click();
    await expect($('[data-testid="atlas-viewport"]')).toHaveAttribute('data-empty-kind', 'no-results');
    await expect($('[data-testid="atlas-empty-open-samples"]')).not.toExist();
    await expect($('[data-testid="atlas-empty-clear-filters"]')).toBeDisplayed();
    await $('[data-testid="atlas-empty-clear-filters"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('image-71.png');
  });

  it('toggles the diagnostic journal from the status bar', async () => {
    await showBalancedChrome();
    await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();
    await $('[data-testid="diagnostic-console-toggle"]').click();
    await expect($('[data-testid="atlas-diagnostic-console"]')).toBeDisplayed();
    await expect($('[data-testid="diagnostic-console-copy"]')).toBeDisplayed();
    await expect($('[data-testid="diagnostic-displayed-preview"]')).toBeDisplayed();
    await expect($('[data-testid="diagnostic-displayed-preview"]')).toHaveText(
      expect.stringContaining('Affichage'),
    );
    const expectedDiagnosticShortcut = await browser.execute(() =>
      /Mac|iPhone|iPad/.test(navigator.platform) ? '⌥⌘J' : 'Ctrl+Alt+J',
    );
    await expect($('[data-testid="diagnostic-console-shortcut"]')).toHaveText(expectedDiagnosticShortcut);
    await expect($('[data-testid="diagnostic-console-log"]')).toHaveText(
      expect.stringContaining(expectedDiagnosticShortcut),
    );
    const geometry = await browser.execute(() => {
      const journal = document.querySelector<HTMLElement>('[data-testid="atlas-diagnostic-console"]');
      const status = document.querySelector<HTMLElement>('[data-testid="atlas-status"]');
      if (!journal || !status) throw new Error('Missing diagnostic journal or status bar');
      const journalRect = journal.getBoundingClientRect();
      const statusRect = status.getBoundingClientRect();
      return {
        journalBottom: journalRect.bottom,
        journalHeight: journalRect.height,
        statusTop: statusRect.top,
        statusHeight: statusRect.height,
      };
    });
    expect(geometry.journalHeight).toBeGreaterThan(100);
    expect(Math.abs(geometry.journalBottom - geometry.statusTop)).toBeLessThanOrEqual(1);
    expect(geometry.statusHeight).toBeLessThanOrEqual(32);
    const close = $('[data-testid="diagnostic-console-close"]');
    await expect(close).toHaveAttribute('aria-label', 'Fermer le journal');
    await close.click();
    await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();
  });

  it('switches Grid and Canvas deterministically', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
  });

  it('walks the grid result from the keyboard and selects the whole filtered set', async () => {
    await showBalancedChrome();
    const rootId = '41000000-0000-4000-8000-000000000001';
    const locationKeys = Array.from(
      { length: 6 },
      (_, index) => `41000000-0000-4000-8000-${(index + 1).toString().padStart(12, '0')}`,
    );
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const { rootId: payloadRootId, locationKeys: payloadLocationKeys } = payload;
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [
          {
            rootId: payloadRootId,
            rootPath: '/synthetic/grid-keyboard',
            total: payloadLocationKeys.length,
            offset: 0,
            assets: payloadLocationKeys.map((locationKey, index) => ({
              assetId: `grid-asset-${index}`,
              locationKey,
              layoutIndex: index,
              rootId: payloadRootId,
              relativePath: `grid-${index}.png`,
              fileName: `grid-${index}.png`,
              mediaType: 'image/png',
              width: index % 2 === 0 ? 1_600 : 900,
              height: index % 2 === 0 ? 900 : 1_600,
              rating: 0,
              favorite: false,
              label: null,
              missing: false,
              geometryRevision: 0,
              quarterTurns: 0,
              straightenDegrees: 0,
              crop: null,
              previewCachePath: null,
            })),
          },
        ]);
      },
      { rootId, locationKeys },
    );

    await expect($('[data-testid="library-total"]')).toHaveText('6');
    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[0]);
    await browser.keys('ArrowRight');
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[1]);
    await browser.keys('End');
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[5]);
    await browser.keys('Home');
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[0]);
    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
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
    });
    expect((await readLibrarySelection()).selectedLocationKeys).toEqual(locationKeys);
    await expect($('[data-testid="layout-compare"]')).toBeEnabled();
  });

  it('opens a Space preview, persistent Focus and 100% inspection without deselecting on Escape', async () => {
    await showBalancedChrome();
    const rootId = '51000000-0000-4000-8000-000000000001';
    const locationKeys = Array.from(
      { length: 2 },
      (_, index) => `51000000-0000-4000-8000-${(index + 1).toString().padStart(12, '0')}`,
    );
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const { rootId: payloadRootId, locationKeys: payloadLocationKeys } = payload;
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [
          {
            rootId: payloadRootId,
            rootPath: '/synthetic/focus-inspect',
            total: payloadLocationKeys.length,
            offset: 0,
            assets: payloadLocationKeys.map((locationKey, index) => ({
              assetId: `focus-asset-${index}`,
              locationKey,
              layoutIndex: index,
              rootId: payloadRootId,
              relativePath: `focus-${index}.png`,
              fileName: `focus-${index}.png`,
              mediaType: 'image/png',
              width: 2_000,
              height: 1_200,
              rating: 0,
              favorite: false,
              label: null,
              missing: false,
              geometryRevision: 0,
              quarterTurns: 0,
              straightenDegrees: 0,
              crop: null,
              previewCachePath: null,
            })),
          },
        ]);
      },
      { rootId, locationKeys },
    );

    await expect($('[data-testid="library-total"]')).toHaveText('2');
    const app = $('[data-testid="atlas-app"]');
    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[0]);
    await browser.keys('Space');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect(app).toHaveAttribute('data-focus-session', 'preview');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
    await $('[data-testid="diagnostic-console-toggle"]').click();
    await expect($('[data-testid="diagnostic-displayed-preview"]')).toHaveText(
      expect.stringContaining('2000×1200'),
    );
    await $('[data-testid="diagnostic-console-close"]').click();
    await expect($('[data-testid="focus-navigate-previous"]')).toBeDisplayed();
    await expect($('[data-testid="focus-navigate-previous"]')).toBeDisabled();
    await expect($('[data-testid="focus-navigate-next"]')).toBeEnabled();
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 2');
    await $('[data-testid="focus-navigate-next"]').click();
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[1]);
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 2');
    await $('[data-testid="focus-navigate-previous"]').click();
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[0]);
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 2');
    await expect($('[data-testid="focus-actual-size"]')).toBeDisplayed();
    await $('[data-testid="focus-actual-size"]').click();
    await expect(app).toHaveAttribute('data-focus-inspect', 'actual');
    await expect(app).toHaveAttribute('data-inspect-immersive', 'true');
    await expect($('[data-testid="atlas-toolbar"]')).not.toBeDisplayed();
    await expect($('[data-testid="focus-navigate-previous"]')).toBeDisplayed();
    await expect($('[data-testid="focus-navigate-next"]')).toBeDisplayed();
    await expect($('[data-testid="focus-navigate-next"]')).toBeEnabled();
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
    await expect(app).toHaveAttribute('data-inspect-immersive', 'false');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[0]);
    await $('[data-testid="focus-actual-size"]').click();
    await expect(app).toHaveAttribute('data-focus-inspect', 'actual');
    await $('[data-testid="focus-navigate-next"]').click();
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[1]);
    await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
    await expect(app).toHaveAttribute('data-inspect-immersive', 'false');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 2');
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
    await expect(app).toHaveAttribute('data-focus-session', 'none');
    expect((await readLibrarySelection()).selectedLocationKey).toBe(locationKeys[1]);

    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    await browser.keys('Enter');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect(app).toHaveAttribute('data-focus-session', 'persistent');
    await browser.keys('Space');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect(app).toHaveAttribute('data-focus-session', 'persistent');
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
  });

  it('walks neighbouring photos from the optional filmstrip', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000082';
    const files = ['strip-a.png', 'strip-b.png', 'strip-c.png'] as const;
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/filmstrip-library',
        total: files.length,
        offset: 0,
        assets: files.map((fileName, index) => ({
          ...makeLibraryAsset(rootId, String(82 + index)),
          relativePath: fileName,
          fileName,
          layoutIndex: index,
        })),
      },
    );
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    await expect($('[data-testid="photo-filmstrip"]')).toBeDisplayed();
    await expect($('[data-testid="photo-filmstrip"]')).toHaveAttribute('aria-label', 'Images voisines');
    await expect($('[data-testid="photo-filmstrip-item"][data-selected="true"]')).toHaveAttribute(
      'aria-label',
      'strip-a.png',
    );
    await $('[data-testid="photo-filmstrip-item"][data-layout-index="1"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('strip-b.png');
    await expect($('[data-testid="photo-filmstrip-item"][data-selected="true"]')).toHaveAttribute(
      'aria-label',
      'strip-b.png',
    );
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    await $('[aria-labelledby="pref-photo-filmstrip-label"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="photo-filmstrip"]')).not.toExist();
    await expect($('[data-testid="focus-navigate-next"]')).toBeDisplayed();
  });

  it('remembers the Photo background without sending pixels through the chrome', async () => {
    await showBalancedChrome();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-photo-background', 'theme');
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    await $('[data-testid="pref-photo-background-black"]').click();
    await expect($('[data-testid="pref-photo-background-black"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-photo-background', 'black');
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-photo-background', 'black');
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    await $('[data-testid="pref-photo-background-checker"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-photo-background', 'checker');
  });

  it('shows a Photo histogram from inspect bins without sending pixels', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000083';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/histogram-library',
        total: 1,
        offset: 0,
        assets: [
          {
            ...makeLibraryAsset(rootId, '83'),
            relativePath: 'histogram.png',
            fileName: 'histogram.png',
            layoutIndex: 0,
          },
        ],
      },
    );
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('histogram.png');
    await expect($('[data-testid="inspector-histogram"]')).toBeDisplayed();
    await expect($('[data-testid="inspector-histogram"]')).toHaveAttribute('aria-label', 'Histogramme');
  });

  it('compares two to six selected images and returns to the browsing layout', async () => {
    await showBalancedChrome();
    const rootId = '40000000-0000-4000-8000-000000000001';
    const locationKeys = Array.from(
      { length: 4 },
      (_, index) => `40000000-0000-4000-8000-${(index + 10).toString().padStart(12, '0')}`,
    );
    await browser.execute(
      (payload) => {
        const { rootId: payloadRootId, locationKeys: payloadLocationKeys } = payload;
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
        Reflect.apply(hydrateLibrary, bridge, [
          {
            rootId: payloadRootId,
            rootPath: '/synthetic/compare',
            total: payloadLocationKeys.length,
            offset: 0,
            assets: payloadLocationKeys.map((locationKey, index) => ({
              assetId: `compare-asset-${index}`,
              locationKey,
              layoutIndex: index,
              rootId: payloadRootId,
              relativePath: `compare-${index}.png`,
              fileName: `compare-${index}.png`,
              mediaType: 'image/png',
              width: index % 2 === 0 ? 1_600 : 900,
              height: index % 2 === 0 ? 900 : 1_600,
              rating: 0,
              favorite: false,
              label: null,
              missing: false,
              geometryRevision: 0,
              quarterTurns: 0,
              straightenDegrees: 0,
              crop: null,
              previewCachePath: null,
            })),
          },
        ]);
      },
      { rootId, locationKeys },
    );

    const compare = $('[data-testid="layout-compare"]');
    await expect(compare).toBeDisabled();
    await browser.execute((keys) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing location selection bridge');
      Reflect.apply(selectLocation, bridge, [keys[1], 'toggle']);
      Reflect.apply(selectLocation, bridge, [keys[2], 'toggle']);
    }, locationKeys);
    await expect(compare).toBeEnabled();
    await compare.click();
    const app = $('[data-testid="atlas-app"]');
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    await expect(compare).toHaveAttribute('aria-pressed', 'true');
    const compareLink = $('[data-testid="compare-link"]');
    await expect(compareLink).toBeDisplayed();
    await expect(compareLink).toHaveAttribute('aria-pressed', 'true');
    await expect(compareLink).toHaveAttribute('aria-label', 'Même détail');
    await compareLink.click();
    await expect(compareLink).toHaveAttribute('aria-pressed', 'false');
    await expect(compareLink).toHaveAttribute('aria-label', 'Détail libre');
    await compareLink.click();
    await expect(compareLink).toHaveAttribute('aria-pressed', 'true');
    await expect($('[data-testid="active-image-position"]')).toHaveText('3 / 3');

    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    await browser.keys('ArrowLeft');
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 3');
    await expect($('[data-testid="inspector-name"]')).toHaveText('compare-1.png');
    await browser.keys('Home');
    await expect($('[data-testid="active-image-position"]')).toHaveText('1 / 3');
    await $('[data-testid="layout-focus"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect($('[data-testid="active-image-position"]')).toHaveAttribute(
      'data-navigation-scope',
      'selection',
    );
    await $('[data-testid="active-image-next"]').click();
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 3');
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    await expect($('[data-testid="active-image-position"]')).toHaveText('2 / 3');
    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    await browser.keys('c');
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');

    await compare.click();
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    await $('[data-testid="viewer-options-trigger"]').click();
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();

    await browser.keys('Escape');

    await expect($('[data-testid="viewer-options-menu"]')).not.toExist();
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    await chooseViewerOption('interface-mode-toggle');
    await expect(app).toHaveAttribute('data-interface-mode', 'spatial');
    await expect(app).toHaveAttribute('data-layout-mode', 'compare');
    await expect($('[data-testid="spatial-view-dock"] [data-testid="layout-compare"]')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
    await chooseViewerOption('interface-mode-toggle');
  });

  it('offers a persistent optional spatial interface without changing viewer modes', async () => {
    let app = $('[data-testid="atlas-app"]');
    if ((await app.getAttribute('data-interface-mode')) === 'spatial') {
      await chooseViewerOption('interface-mode-toggle');
    }
    await expect(app).toHaveAttribute('data-interface-mode', 'gallery');
    await expect($('[data-testid="spatial-view-dock"]')).not.toExist();

    await chooseViewerOption('interface-mode-toggle');
    await expect(app).toHaveAttribute('data-interface-mode', 'spatial');
    await expect($('[data-testid="spatial-view-dock"]')).toBeDisplayed();
    await expect(
      $('[data-testid="spatial-view-dock"] [data-testid="command-palette-trigger"]'),
    ).toBeDisplayed();
    await expect($('[data-testid="spatial-view-dock"] [data-testid="camera-reset"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-toolbar"] [data-testid="command-palette-trigger"]')).not.toExist();
    await expect($('[data-testid="atlas-toolbar"] [data-testid="camera-reset"]')).not.toExist();
    await expect($('[data-testid="layout-switcher"]')).toHaveAttribute('data-floating', 'true');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await expect($('[data-testid="canvas-reveal-selection"]')).toBeDisplayed();

    await browser.url('/');
    app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed();
    await expect(app).toHaveAttribute('data-interface-mode', 'spatial');

    await chooseViewerOption('interface-mode-toggle');
    await expect(app).toHaveAttribute('data-interface-mode', 'gallery');
    await expect($('[data-testid="spatial-view-dock"]')).not.toExist();
    await expect($('[data-testid="layout-switcher"]')).toHaveAttribute('data-floating', 'false');
    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
  });

  it('persists a highly customizable interface and keeps settings recoverable in image-only mode', async () => {
    await showBalancedChrome();
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="preferences-trigger"]').click();
    await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();

    await $('[data-testid="theme-style-shadcn"]').click();
    await $('[data-testid="theme-light"]').click();
    await expect(app).toHaveAttribute('data-theme-style', 'shadcn');
    await expect(app).toHaveAttribute('data-theme', 'light');

    await $('[data-testid="font-family-humanist"]').click();
    await $('[data-testid="font-scale"]').click();
    await browser.keys([
      'Home',
      'ArrowRight',
      'ArrowRight',
      'ArrowRight',
      'ArrowRight',
      'ArrowRight',
      'ArrowRight',
    ]);
    await expect(app).toHaveAttribute('data-font-family', 'humanist');
    await expect(app).toHaveAttribute('data-font-scale', '1.2');
    const typography = await browser.execute(() => {
      const application = document.querySelector('[data-testid="atlas-app"]');
      const panelTitle = document.querySelector('[data-testid="preferences-panel"] h2');
      if (!(application instanceof HTMLElement) || !(panelTitle instanceof HTMLElement)) {
        throw new TypeError('Missing typography verification surface');
      }
      return {
        fontFamily: getComputedStyle(application).fontFamily,
        panelTitleSize: Number.parseFloat(getComputedStyle(panelTitle).fontSize),
      };
    });
    expect(typography.fontFamily).toContain('Avenir Next');
    expect(typography.panelTitleSize).toBeCloseTo(21.6, 1);

    await $('[data-testid="preferences-tab-interface"]').click();
    const favoritesSwitch = $('[aria-labelledby="pref-favorites-label"]');
    await favoritesSwitch.click();
    await expect($('[data-testid="filter-favorite"]')).not.toExist();
    await favoritesSwitch.click();
    await expect($('[data-testid="filter-favorite"]')).toExist();
    const preferencesAccessibility = await new AxeBuilder({ client: browser })
      .include('[data-testid="preferences-panel"]')
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(preferencesAccessibility.violations).toEqual([]);

    await $('[data-testid="preferences-tab-shortcuts"]').click();
    await expect($('[data-testid="shortcut-zoomIn"]')).toHaveText('+');
    await expect($('[data-testid="shortcut-zoomOut"]')).toHaveText('-');
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-minimal"]').click();
    await expect(app).toHaveAttribute('data-toolbar-visible', 'true');
    await expect(app).toHaveAttribute('data-status-visible', 'false');
    await expect($('[data-testid="atlas-sidebar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-inspector"]')).not.toBeDisplayed();
    await $('[data-testid="preferences-preset-image-only"]').click();
    await expect(app).toHaveAttribute('data-toolbar-visible', 'false');
    await expect($('[data-testid="atlas-sidebar"]')).not.toBeDisplayed();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="preferences-panel"]')).not.toExist();

    await browser.execute(() => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: ',',
          metaKey: /Mac/.test(navigator.platform),
          ctrlKey: !/Mac/.test(navigator.platform),
          bubbles: true,
        }),
      );
    });
    await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-balanced"]').click();
    await expect(app).toHaveAttribute('data-toolbar-visible', 'true');
    await expect(app).toHaveAttribute('data-status-visible', 'true');
    await expect($('[data-testid="atlas-sidebar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-inspector"]')).toBeDisplayed();

    await $('[data-testid="preferences-tab-appearance"]').click();
    await expect(app).toHaveAttribute('data-font-family', 'humanist');
    await expect(app).toHaveAttribute('data-font-scale', '1.2');
    await $('[data-testid="theme-style-macos"]').click();
    await $('[data-testid="theme-dark"]').click();
    await $('[data-testid="font-family-geist"]').click();
    await $('[data-testid="font-scale"]').click();
    await browser.keys(['Home', 'ArrowRight', 'ArrowRight']);
    await $('[data-testid="preferences-done"]').click();
  });

  it('keeps the spatial canvas and dock inside the minimum desktop window', async () => {
    await browser.setWindowSize(1_024, 700);
    try {
      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-interface-mode')) !== 'spatial') {
        await chooseViewerOption('interface-mode-toggle');
      }

      const geometry = await browser.execute(() => {
        const viewport = document.querySelector('[data-testid="atlas-viewport"]');
        const dock = document.querySelector('[data-testid="spatial-view-dock"]');
        const toolbar = document.querySelector('[data-testid="atlas-toolbar"]');
        if (!(viewport instanceof HTMLElement) || !(dock instanceof HTMLElement)) {
          throw new TypeError('Missing spatial viewport geometry');
        }
        if (!(toolbar instanceof HTMLElement)) throw new TypeError('Missing application toolbar');
        const viewportRect = viewport.getBoundingClientRect();
        const dockRect = dock.getBoundingClientRect();
        return {
          viewportWidth: viewportRect.width,
          dockLeft: dockRect.left,
          dockRight: dockRect.right,
          viewportLeft: viewportRect.left,
          viewportRight: viewportRect.right,
          rootScrollWidth: document.documentElement.scrollWidth,
          rootClientWidth: document.documentElement.clientWidth,
          toolbarScrollWidth: toolbar.scrollWidth,
          toolbarClientWidth: toolbar.clientWidth,
        };
      });

      expect(geometry.viewportWidth).toBeGreaterThanOrEqual(480);
      expect(geometry.dockLeft).toBeGreaterThanOrEqual(geometry.viewportLeft);
      expect(geometry.dockRight).toBeLessThanOrEqual(geometry.viewportRight);
      expect(geometry.rootScrollWidth).toBe(geometry.rootClientWidth);
      expect(geometry.toolbarScrollWidth).toBe(geometry.toolbarClientWidth);
    } finally {
      await browser.setWindowSize(1_440, 1_000);
      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-interface-mode')) === 'spatial') {
        await chooseViewerOption('interface-mode-toggle');
      }
    }
  });

  it('keeps resting chrome flat and reserves fill for active state', async () => {
    await showBalancedChrome();
    const restingChrome = await browser.execute(() => {
      const panelSelectors = [
        '[data-testid="atlas-toolbar"]',
        '[data-testid="atlas-sidebar"]',
        '[data-testid="atlas-inspector"]',
        '[data-testid="atlas-status"]',
      ];
      const selectors = [
        ...panelSelectors,
        '[data-testid="layout-switcher"]',
        '[data-testid="command-palette-trigger"]',
      ];
      const frame = document.querySelector('[data-testid="atlas-app"]');
      if (!frame) throw new TypeError('Missing application frame');
      const chromeBackground = getComputedStyle(frame).backgroundColor;
      return selectors.map((selector) => {
        const element = document.querySelector(selector);
        if (!(element instanceof HTMLElement)) throw new TypeError(`Missing ${selector}`);
        const style = getComputedStyle(element);
        return {
          backgroundColor: style.backgroundColor,
          borderWidth: style.borderWidth,
          expectedBackground: panelSelectors.includes(selector) ? chromeBackground : 'rgba(0, 0, 0, 0)',
        };
      });
    });
    expect(
      restingChrome.every(
        ({ backgroundColor, expectedBackground }) => backgroundColor === expectedBackground,
      ),
    ).toBe(true);
    expect(restingChrome.every(({ borderWidth }) => borderWidth === '0px')).toBe(true);

    const modeBackgrounds = await browser.execute(() =>
      [...document.querySelectorAll('[data-testid^="layout-"]')]
        .filter((element): element is HTMLButtonElement => element instanceof HTMLButtonElement)
        .map((button) => ({
          active: button.getAttribute('aria-pressed') === 'true',
          backgroundColor: getComputedStyle(button).backgroundColor,
        })),
    );
    expect(modeBackgrounds.filter(({ active }) => active)).toHaveLength(1);
    expect(modeBackgrounds.find(({ active }) => active)?.backgroundColor).not.toMatch(
      /transparent|rgba\(0, 0, 0, 0\)/,
    );
    expect(
      modeBackgrounds
        .filter(({ active }) => !active)
        .every(
          ({ backgroundColor }) =>
            backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
        ),
    ).toBe(true);
    const inspectorSurfaces = await browser.execute(() => {
      const inspector = document.querySelector('[data-testid="atlas-inspector"]');
      if (!(inspector instanceof HTMLElement)) throw new TypeError('Missing inspector');
      return [...inspector.children].map((child) => {
        const style = getComputedStyle(child);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
    });
    expect(
      inspectorSurfaces.every(
        ({ backgroundColor, borderWidth }) =>
          (backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent') &&
          borderWidth === '0px',
      ),
    ).toBe(true);

    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const paletteSurfaces = await browser.execute(() => {
      const palette = document.querySelector('[data-testid="command-palette"]');
      const header = palette?.querySelector('div');
      if (!(palette instanceof HTMLElement) || !(header instanceof HTMLElement)) {
        throw new TypeError('Missing command palette surface');
      }
      const controls = [...palette.querySelectorAll('button')].map((button) => {
        const style = getComputedStyle(button);
        return {
          testId: button.getAttribute('data-testid'),
          pressed: button.getAttribute('aria-pressed') === 'true',
          backgroundColor: style.backgroundColor,
          borderWidth: style.borderWidth,
        };
      });
      const paletteStyle = getComputedStyle(palette);
      const headerStyle = getComputedStyle(header);
      return {
        palette: { backgroundColor: paletteStyle.backgroundColor },
        header: { borderBottomWidth: headerStyle.borderBottomWidth },
        controls,
      };
    });
    expect(paletteSurfaces.palette.backgroundColor).not.toMatch(/transparent|rgba\(0, 0, 0, 0\)/);
    expect(paletteSurfaces.header.borderBottomWidth).toBe('0px');
    const pressedScope = paletteSurfaces.controls.find(
      (control) => control.testId === 'search-scope-active' && control.pressed,
    );
    const quietControls = paletteSurfaces.controls.filter((control) => control !== pressedScope);
    expect(pressedScope?.backgroundColor).not.toMatch(/transparent|rgba\(0, 0, 0, 0\)/);
    expect(
      quietControls.every(
        ({ backgroundColor, borderWidth }) =>
          (backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent') &&
          borderWidth === '0px',
      ),
    ).toBe(true);
    expect(pressedScope?.borderWidth).toBe('0px');
    await browser.keys('Escape');
  });

  it('opens and filters the command palette', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const input = $('[data-testid="command-palette-input"]');
    await input.setValue('Canvas');
    await expect($('[data-testid="command-canvas"]')).toBeDisplayed();
  });

  it('announces the platform diagnostic shortcut in the palette and preferences', async () => {
    const expectedDiagnosticShortcut = await browser.execute(() =>
      /Mac|iPhone|iPad/.test(navigator.platform) ? '⌥⌘J' : 'Ctrl+Alt+J',
    );
    const expectedPreferencesShortcut = await browser.execute(() =>
      /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘,' : 'Ctrl+,',
    );
    await pressPrimaryKey('k');
    await $('[data-testid="command-palette-input"]').setValue('journal');
    await expect($('[data-testid="command-diagnostic-console"]')).toHaveText(
      expect.stringContaining(expectedDiagnosticShortcut),
    );
    await browser.keys('Escape');
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-interface"]').click();
    await expect($('[data-testid="preferences-open-shortcut"]')).toHaveText(expectedPreferencesShortcut);
    await $('[data-testid="preferences-done"]').click();
  });

  it('explains how to enable library search when no folder is indexed', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    const activeScope = $('[data-testid="search-scope-active"]');
    const libraryScope = $('[data-testid="search-scope-library"]');
    await expect(activeScope).toHaveAttribute('aria-pressed', 'true');
    await expect(libraryScope).toHaveAttribute('aria-pressed', 'false');
    await libraryScope.click();
    await expect(libraryScope).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('Escape');
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="search-scope-active"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="command-palette-input"]').setValue('bretagne');
    const results = $('[data-testid="library-search-results"]');
    await expect(results).toBeDisplayed();
    await expect(results).toHaveText(expect.stringContaining('Ajoutez d’abord un dossier'));
  });

  it('supports the keyboard command-palette path and escape dismissal', async () => {
    await pressPrimaryKey('k');
    const palette = $('[data-testid="command-palette"]');
    await expect(palette).toBeDisplayed();
    await expect(palette).toHaveAttribute('role', 'dialog');
    await expect($('[data-testid="command-restart-media-worker"]')).not.toExist();
    await browser.keys('Escape');
    await expect(palette).not.toBeDisplayed();
  });

  it('runs a palette command from the keyboard and keeps rotation inert without a target', async () => {
    await pressPrimaryKey('k');
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    await $('[data-testid="command-palette-input"]').setValue('Canvas');
    await expect($('[data-testid="command-canvas"]')).toBeDisplayed();
    await browser.keys('Enter');
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'canvas');
    await pressPrimaryKey('k');
    await $('[data-testid="command-palette-input"]').setValue('tourner');
    await expect($('[data-testid="command-rotate-clockwise"]')).toHaveAttribute('aria-disabled', 'true');
    await browser.keys('Enter');
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    await browser.keys('Escape');
  });

  it('shows a newly recorded shortcut in the palette', async () => {
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-shortcuts"]').click();
    const record = $('[data-testid="shortcut-enterFocus"]');
    await record.click();
    await expect(record).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('v');
    await expect(record).toHaveText('V');
    await $('[data-testid="preferences-done"]').click();
    await pressPrimaryKey('k');
    await $('[data-testid="command-palette-input"]').setValue('Photo');
    await expect($('[data-testid="command-focus"]')).toHaveText(expect.stringContaining('V'));
    await browser.keys('Escape');
  });

  it('has no automated WCAG A/AA violations in the React chrome', async () => {
    const results = await new AxeBuilder({ client: browser })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(results.violations).toEqual([]);
  });

  it('toggles the visual theme without reloading', async () => {
    const app = $('[data-testid="atlas-app"]');
    const before = await app.getAttribute('data-theme');
    expect(before).not.toBeNull();
    if (before === null) throw new TypeError('The app theme attribute is missing');
    await chooseViewerOption('theme-toggle');
    await expect(app).not.toHaveAttribute('data-theme', before);
    const results = await new AxeBuilder({ client: browser })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(results.violations).toEqual([]);
  });

  it('previews and confirms a flat, location-scoped batch rename', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000001';
    const assetId = '00000000-0000-4000-8000-000000000002';
    const firstLocation = '00000000-0000-4000-8000-000000000003';
    const secondLocation = '00000000-0000-4000-8000-000000000004';
    const previewId = '00000000-0000-4000-8000-000000000005';
    const undoPreviewId = '00000000-0000-4000-8000-000000000006';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing Infinite Viewer E2E bridge');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        const installRenameScenario = Reflect.get(bridge, 'installRenameScenario');
        if (typeof hydrateLibrary !== 'function' || typeof installRenameScenario !== 'function') {
          throw new TypeError('Incomplete Infinite Viewer E2E bridge');
        }
        Reflect.apply(hydrateLibrary, bridge, [payload.library]);
        Reflect.apply(installRenameScenario, bridge, [payload.rename]);
      },
      {
        library: {
          rootId,
          rootPath: '/synthetic/library',
          total: 2,
          offset: 0,
          assets: [
            {
              assetId,
              locationKey: firstLocation,
              layoutIndex: 0,
              rootId,
              relativePath: 'avant-a.png',
              fileName: 'avant-a.png',
              mediaType: 'image/png',
              width: 1_200,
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
            },
            {
              assetId,
              locationKey: secondLocation,
              layoutIndex: 1,
              rootId,
              relativePath: 'avant-b.png',
              fileName: 'avant-b.png',
              mediaType: 'image/png',
              width: 1_200,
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
            },
          ],
        },
        rename: {
          preview: {
            previewId,
            planHash: '11'.repeat(32),
            analysisHash: '22'.repeat(32),
            entryCount: 1,
            entries: [
              {
                assetId,
                locationKey: firstLocation,
                sourceName: 'avant-a.png',
                targetName: 'apres-001.png',
              },
            ],
          },
          execution: { operationId: previewId, state: 'completed', renamedCount: 1 },
          executionDelayMs: 250,
          operationsAfterForward: [
            {
              operationId: previewId,
              rootId,
              kind: 'forward',
              parentOperationId: null,
              state: 'completed',
              entryCount: 1,
              revision: '7',
              createdAtMs: '1000',
              updatedAtMs: '2000',
              availableAction: 'undo',
            },
          ],
          undo: {
            preview: {
              previewId: undoPreviewId,
              planHash: '33'.repeat(32),
              analysisHash: '44'.repeat(32),
              entryCount: 1,
              entries: [
                {
                  assetId,
                  locationKey: firstLocation,
                  sourceName: 'apres-001.png',
                  targetName: 'avant-a.png',
                },
              ],
            },
            execution: { operationId: undoPreviewId, state: 'completed', renamedCount: 1 },
            executionDelayMs: 1_000,
          },
        },
      },
    );

    await $('[data-testid="rename-open"]').click();
    const panel = $('[data-testid="rename-panel"]');
    await expect(panel).toBeDisplayed();
    await $('[data-testid="rename-preview"]').click();
    await expect($('[data-testid="rename-preview-row"]')).toHaveText(
      expect.stringContaining('apres-001.png'),
    );
    await pressPrimaryKey('k');
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();

    const surfaces = await browser.execute(() => {
      const renamePanel = document.querySelector('[data-testid="rename-panel"]');
      if (!(renamePanel instanceof HTMLElement)) throw new TypeError('Missing rename panel');
      const panelBackground = getComputedStyle(renamePanel).backgroundColor;
      const buttonBackgrounds = [...renamePanel.querySelectorAll('button')].map(
        (button) => getComputedStyle(button).backgroundColor,
      );
      const activeBackgrounds = [
        ...document.querySelectorAll('[data-testid="layout-switcher"] [aria-pressed="true"]'),
      ].map((element) => getComputedStyle(element).backgroundColor);
      const describedBy = renamePanel
        .querySelector<HTMLInputElement>('[data-testid="rename-template"]')
        ?.getAttribute('aria-describedby');
      const description = describedBy ? document.querySelector(`#${CSS.escape(describedBy)}`) : null;
      const supportingFontSizes = [
        description,
        renamePanel.querySelector('[data-testid="rename-preview-row"]'),
      ].map((element) => (element ? Number.parseFloat(getComputedStyle(element).fontSize) : 0));
      return { panelBackground, buttonBackgrounds, activeBackgrounds, describedBy, supportingFontSizes };
    });
    expect(
      [surfaces.panelBackground, ...surfaces.buttonBackgrounds].every(
        (backgroundColor) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    expect(
      surfaces.activeBackgrounds.filter(
        (backgroundColor) => backgroundColor !== 'rgba(0, 0, 0, 0)' && backgroundColor !== 'transparent',
      ),
    ).toHaveLength(1);
    expect(surfaces.describedBy).toBeTruthy();
    expect(surfaces.supportingFontSizes.every((fontSize) => fontSize >= 11)).toBe(true);

    const confirm = $('[data-testid="rename-confirm"]');
    const primaryColor = await confirm.getCSSProperty('color');
    await confirm.moveTo();
    const hoveredPrimaryColor = await confirm.getCSSProperty('color');
    expect(hoveredPrimaryColor.value).toBe(primaryColor.value);

    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const setLibraryReadDelay =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'setLibraryReadDelay') : null;
      if (typeof setLibraryReadDelay !== 'function') throw new TypeError('Missing read delay bridge');
      Reflect.apply(setLibraryReadDelay, bridge, [800]);
    });
    await confirm.click();
    await expect($('[data-testid="open-folder"]')).toBeDisabled();
    await waitForLibraryRefreshStart();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const navigateBrowseWindow =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'navigateBrowseWindow') : null;
      if (typeof navigateBrowseWindow !== 'function') throw new TypeError('Missing navigation bridge');
      Reflect.apply(navigateBrowseWindow, bridge, [1, 1]);
    });
    await expect($('[data-testid="rename-complete"]')).toHaveText(
      expect.stringContaining('1 fichier renommé'),
    );
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Rouvrez le dossier'));
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const setLibraryReadDelay =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'setLibraryReadDelay') : null;
      if (typeof setLibraryReadDelay !== 'function') throw new TypeError('Missing read delay bridge');
      Reflect.apply(setLibraryReadDelay, bridge, [0]);
    });
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="rename-history-undo"]')).toBeDisplayed();
    await $('[data-testid="rename-history-undo"]').click();
    await $('[data-testid="rename-undo-preview"]').click();
    await expect($('[data-testid="rename-preview-row"]')).toHaveText(expect.stringContaining('avant-a.png'));
    await expect($('[data-testid="rename-undo-confirm"]')).toBeDisplayed();
    const undoBackgrounds = await browser.execute(() => {
      const undoPanel = document.querySelector('[data-testid="rename-panel"]');
      if (!(undoPanel instanceof HTMLElement)) throw new TypeError('Missing Undo preview panel');
      return [undoPanel, ...undoPanel.querySelectorAll('button')].map(
        (element) => getComputedStyle(element).backgroundColor,
      );
    });
    expect(
      undoBackgrounds.every(
        (backgroundColor) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    const undoAccessibility = await new AxeBuilder({ client: browser })
      .include('[data-testid="rename-panel"]')
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(undoAccessibility.violations).toEqual([]);
    await $('[data-testid="rename-undo-confirm"]').click();
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Rétablissement…'));
    await expect($('[data-testid="rename-undo-complete"]')).toHaveText(
      expect.stringContaining('1 nom d’origine rétabli'),
    );
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const navigateBrowseWindow =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'navigateBrowseWindow') : null;
      if (typeof navigateBrowseWindow !== 'function') throw new TypeError('Missing navigation bridge');
      Reflect.apply(navigateBrowseWindow, bridge, [0, 2]);
    });
    expect(await $('[data-testid="rename-panel"]').getText()).not.toContain('Rouvrez le dossier');
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('avant-a.png');
    await browser.execute((locationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing location selection bridge');
      Reflect.apply(selectLocation, bridge, [locationKey]);
    }, secondLocation);
    await expect($('[data-testid="inspector-name"]')).toHaveText('avant-b.png');
  });

  it('synthetically rehydrates a persisted Undo without a previous React preview', async () => {
    await showBalancedChrome();
    const rootId = '00000000-0000-4000-8000-000000000011';
    const assetId = '00000000-0000-4000-8000-000000000012';
    const locationKey = '00000000-0000-4000-8000-000000000013';
    const operationId = '00000000-0000-4000-8000-000000000014';
    const undoPreviewId = '00000000-0000-4000-8000-000000000015';
    await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        const installRenameScenario = Reflect.get(bridge, 'installRenameScenario');
        const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof installRenameScenario !== 'function' || typeof hydrateLibrary !== 'function') {
          throw new TypeError('Incomplete E2E bridge');
        }
        Reflect.apply(installRenameScenario, bridge, [payload.rename]);
        Reflect.apply(hydrateLibrary, bridge, [payload.library]);
      },
      {
        library: {
          rootId,
          rootPath: '/private/synthetic/library',
          total: 1,
          offset: 0,
          assets: [
            {
              assetId,
              locationKey,
              layoutIndex: 0,
              rootId,
              relativePath: 'apres-001.png',
              fileName: 'apres-001.png',
              mediaType: 'image/png',
              width: 1_200,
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
            },
          ],
        },
        rename: {
          operations: [
            {
              operationId,
              rootId,
              kind: 'forward',
              parentOperationId: null,
              state: 'completed',
              entryCount: 1,
              revision: '7',
              createdAtMs: '1000',
              updatedAtMs: '2000',
              availableAction: 'undo',
            },
          ],
          undo: {
            preview: {
              previewId: undoPreviewId,
              planHash: '77'.repeat(32),
              analysisHash: '88'.repeat(32),
              entryCount: 1,
              entries: [
                {
                  assetId,
                  locationKey,
                  sourceName: 'apres-001.png',
                  targetName: 'avant.png',
                },
              ],
            },
            execution: { operationId: undoPreviewId, state: 'completed', renamedCount: 1 },
          },
        },
      },
    );

    const historyAction = $('[data-testid="rename-history-undo"]');
    await expect(historyAction).toHaveText('Rétablir le dernier renommage');
    await historyAction.click();

    await expect($('[data-testid="rename-panel"]')).toBeDisplayed();
    await expect($('[data-testid="rename-panel-title"]')).toBeFocused();
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="rename-history-undo"]')).toBeFocused();
    await $('[data-testid="rename-history-undo"]').click();
    await expect($('[data-testid="rename-preview-row"]')).not.toExist();
    await $('[data-testid="rename-undo-preview"]').click();
    await expect($('[data-testid="rename-preview-row"]')).toHaveText(expect.stringContaining('avant.png'));
    await expect($('[data-testid="rename-undo-confirm"]')).toBeDisplayed();
    const rehydratedUi = await browser.execute(() => {
      const panel = document.querySelector('[data-testid="rename-panel"]');
      if (!(panel instanceof HTMLElement)) throw new TypeError('Missing persisted Undo panel');
      return {
        panelMarkup: panel.outerHTML,
        backgrounds: [panel, ...panel.querySelectorAll('button')].map(
          (element) => getComputedStyle(element).backgroundColor,
        ),
      };
    });
    expect(rehydratedUi.panelMarkup).not.toContain('/private/synthetic/library');
    expect(
      rehydratedUi.backgrounds.every(
        (backgroundColor) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    const accessibility = await new AxeBuilder({ client: browser })
      .include('[data-testid="rename-panel"]')
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(accessibility.violations).toEqual([]);

    await $('[data-testid="rename-undo-confirm"]').click();
    await expect($('[data-testid="rename-undo-complete"]')).toHaveText(
      expect.stringContaining('1 nom d’origine rétabli'),
    );
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const clearSelection =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'clearSelection') : null;
      if (typeof clearSelection !== 'function') throw new TypeError('Missing clear selection bridge');
      Reflect.apply(clearSelection, bridge, []);
    });
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="rename-history-undo"]')).not.toExist();
    await expect($('[data-testid="rename-open"]')).toBeDisabled();
    await expect($('[data-testid="inspector-selection-label"]')).toBeFocused();
    await browser.execute((selectedLocationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const selectLocation =
        bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof selectLocation !== 'function') throw new TypeError('Missing location selection bridge');
      Reflect.apply(selectLocation, bridge, [selectedLocationKey]);
    }, locationKey);
    await expect($('[data-testid="inspector-name"]')).toHaveText('avant.png');
  });

  it('confirms a flat persistent Resume once and fences navigation and root changes', async () => {
    await showBalancedChrome();
    const rootId = '10000000-0000-4000-8000-000000000001';
    const nextRootId = '10000000-0000-4000-8000-000000000002';
    const finalRootId = '10000000-0000-4000-8000-000000000008';
    const raceRootId = '10000000-0000-4000-8000-000000000009';
    const assetId = '10000000-0000-4000-8000-000000000003';
    const firstLocation = '10000000-0000-4000-8000-000000000004';
    const secondLocation = '10000000-0000-4000-8000-000000000005';
    const operationId = '10000000-0000-4000-8000-000000000006';
    const resumeToken = '10000000-0000-4000-8000-000000000007';
    const invalidatedOperationId = '10000000-0000-4000-8000-000000000010';
    const invalidatedResumeToken = '10000000-0000-4000-8000-000000000011';
    const rootRaceOperationId = '10000000-0000-4000-8000-000000000012';
    const rootRaceResumeToken = '10000000-0000-4000-8000-000000000013';
    const makeAsset = (locationKey: string, layoutIndex: number, fileName: string) => ({
      assetId,
      locationKey,
      layoutIndex,
      rootId,
      relativePath: fileName,
      fileName,
      mediaType: 'image/png',
      width: 1_200,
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
    });
    const operation = {
      operationId,
      rootId,
      kind: 'forward',
      parentOperationId: null,
      state: 'publishing',
      entryCount: 2,
      revision: '7',
      createdAtMs: '1000',
      updatedAtMs: '2000',
      availableAction: 'resume',
    };
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        const install = Reflect.get(bridge, 'installRenameScenario');
        const hydrate = Reflect.get(bridge, 'hydrateLibrary');
        if (typeof install !== 'function' || typeof hydrate !== 'function') {
          throw new TypeError('Incomplete E2E bridge');
        }
        Reflect.apply(install, bridge, [payload.rename]);
        Reflect.apply(hydrate, bridge, [payload.library]);
      },
      {
        library: {
          rootId,
          rootPath: '/private/synthetic/resume',
          total: 2,
          offset: 0,
          assets: [
            makeAsset(firstLocation, 0, 'interrompu-a.png'),
            makeAsset(secondLocation, 1, 'interrompu-b.png'),
          ],
        },
        rename: {
          operations: [operation],
          resume: {
            resumeToken,
            result: {
              rootId,
              operationId,
              state: 'completed',
              revision: '8',
              entryCount: 2,
              locationKeys: [firstLocation, secondLocation],
            },
            assetsAfterResume: [
              makeAsset(firstLocation, 0, 'termine-z.png'),
              makeAsset(secondLocation, 1, 'termine-a.png'),
            ],
            executionDelayMs: 1_000,
          },
        },
      },
    );

    await expect($('[data-testid="rename-history-resume"]')).toHaveText('Reprendre le renommage interrompu');
    await $('[data-testid="rename-history-resume"]').click();
    await expect($('[data-testid="rename-panel-title"]')).toBeFocused();
    const resumeSurface = await browser.execute(() => {
      const panel = document.querySelector('[data-testid="rename-panel"]');
      if (!(panel instanceof HTMLElement)) throw new TypeError('Missing Resume panel');
      return {
        markup: panel.outerHTML,
        backgrounds: [panel, ...panel.querySelectorAll('button')].map(
          (element) => getComputedStyle(element).backgroundColor,
        ),
      };
    });
    expect(resumeSurface.markup).not.toContain('/private/synthetic/resume');
    expect(
      resumeSurface.backgrounds.every(
        (backgroundColor) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
      ),
    ).toBe(true);
    expect(
      (
        await new AxeBuilder({ client: browser })
          .include('[data-testid="rename-panel"]')
          .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
          .analyze()
      ).violations,
    ).toEqual([]);
    await browser.execute(() => {
      const confirm = document.querySelector('[data-testid="rename-resume-confirm"]');
      if (!(confirm instanceof HTMLButtonElement)) throw new TypeError('Missing Resume confirmation');
      confirm.click();
      confirm.click();
    });
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Reprise…'));
    await browser.keys('Escape');
    await expect($('[data-testid="rename-panel"]')).toBeDisplayed();
    await expect($('[data-testid="rename-resume-complete"]')).toHaveText('Renommage terminé');
    expect(
      await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const count =
          bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getResumeExecuteCount') : null;
        if (typeof count !== 'function') throw new TypeError('Missing Resume counter');
        return Reflect.apply(count, bridge, []);
      }),
    ).toBe(1);
    expect(
      await browser.execute(
        ({ first, second }) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'getCatalogAssets') : null;
          if (typeof read !== 'function') throw new TypeError('Missing catalogue bridge');
          const assets: unknown = Reflect.apply(read, bridge, []);
          if (!Array.isArray(assets) || assets.length !== 2) return false;
          return (
            Reflect.get(assets[0], 'locationKey') === second &&
            Reflect.get(assets[0], 'fileName') === 'termine-a.png' &&
            Reflect.get(assets[0], 'layoutIndex') === 0 &&
            Reflect.get(assets[1], 'locationKey') === first &&
            Reflect.get(assets[1], 'fileName') === 'termine-z.png' &&
            Reflect.get(assets[1], 'layoutIndex') === 1
          );
        },
        { first: firstLocation, second: secondLocation },
      ),
    ).toBe(true);
    await $('[data-testid="rename-close"]').click();
    await expect($('[data-testid="rename-history-undo"]')).toHaveText('Rétablir le dernier renommage');
    await browser.execute((locationKey) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const select = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'selectLocation') : null;
      if (typeof select !== 'function') throw new TypeError('Missing location selection bridge');
      Reflect.apply(select, bridge, [locationKey]);
    }, firstLocation);
    await expect($('[data-testid="inspector-name"]')).toHaveText('termine-z.png');

    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        Reflect.apply(Reflect.get(bridge, 'installRenameScenario'), bridge, [payload.rename]);
        Reflect.apply(Reflect.get(bridge, 'hydrateLibrary'), bridge, [payload.library]);
      },
      {
        library: {
          rootId: nextRootId,
          rootPath: '/synthetic/resume-root-a',
          total: 1,
          offset: 0,
          assets: [{ ...makeAsset(firstLocation, 0, 'interrompu-a.png'), rootId: nextRootId }],
        },
        rename: {
          operations: [{ ...operation, rootId: nextRootId, entryCount: 1 }],
          resume: {
            resumeToken,
            result: {
              rootId: nextRootId,
              operationId,
              state: 'cancelled',
              revision: '8',
              entryCount: 1,
              locationKeys: [firstLocation],
            },
            executionDelayMs: 500,
          },
        },
      },
    );
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const delay = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'setLibraryReadDelay') : null;
      if (typeof delay !== 'function') throw new TypeError('Missing read delay bridge');
      Reflect.apply(delay, bridge, [800]);
    });
    await $('[data-testid="rename-history-resume"]').click();
    await $('[data-testid="rename-resume-confirm"]').click();
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Reprise…'));
    await waitForLibraryRefreshStart();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
      const navigate = Reflect.get(bridge, 'navigateBrowseWindow');
      if (typeof navigate !== 'function') throw new TypeError('Missing navigation bridge');
      Reflect.apply(navigate, bridge, [1, 1]);
    });
    await expect($('[data-testid="rename-resume-complete"]')).toHaveText('Renommage annulé');
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Rouvrez le dossier'));
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const delay = bridge && typeof bridge === 'object' ? Reflect.get(bridge, 'setLibraryReadDelay') : null;
      if (typeof delay !== 'function') throw new TypeError('Missing read delay bridge');
      Reflect.apply(delay, bridge, [0]);
    });
    await $('[data-testid="rename-close"]').click();

    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        Reflect.apply(Reflect.get(bridge, 'installRenameScenario'), bridge, [payload.rename]);
        Reflect.apply(Reflect.get(bridge, 'hydrateLibrary'), bridge, [payload.library]);
      },
      {
        library: {
          rootId: raceRootId,
          rootPath: '/synthetic/resume-invalidated',
          total: 1,
          offset: 0,
          assets: [{ ...makeAsset(firstLocation, 0, 'interrompu-a.png'), rootId: raceRootId }],
        },
        rename: {
          operations: [
            { ...operation, rootId: raceRootId, operationId: invalidatedOperationId, entryCount: 1 },
          ],
          resume: {
            resumeToken: invalidatedResumeToken,
            result: {
              rootId: raceRootId,
              operationId: invalidatedOperationId,
              state: 'cancelled',
              revision: '8',
              entryCount: 1,
              locationKeys: [firstLocation],
            },
            executeFailureCode: 'staleResume',
          },
        },
      },
    );
    await $('[data-testid="rename-history-resume"]').click();
    await $('[data-testid="rename-resume-confirm"]').click();
    await expect($('[data-testid="rename-panel"]')).not.toExist();
    await expect($('[data-testid="rename-history-resume"]')).not.toExist();
    await expect($('[data-testid="rename-history-attention"]')).not.toExist();

    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        Reflect.apply(Reflect.get(bridge, 'installRenameScenario'), bridge, [payload.rename]);
        Reflect.apply(Reflect.get(bridge, 'hydrateLibrary'), bridge, [payload.library]);
      },
      {
        library: {
          rootId: finalRootId,
          rootPath: '/synthetic/resume-race-a',
          total: 1,
          offset: 0,
          assets: [{ ...makeAsset(firstLocation, 0, 'interrompu-a.png'), rootId: finalRootId }],
        },
        rename: {
          operations: [
            { ...operation, rootId: finalRootId, operationId: rootRaceOperationId, entryCount: 1 },
          ],
          resume: {
            resumeToken: rootRaceResumeToken,
            result: {
              rootId: finalRootId,
              operationId: rootRaceOperationId,
              state: 'cancelled',
              revision: '8',
              entryCount: 1,
              locationKeys: [firstLocation],
            },
            executionDelayMs: 500,
          },
        },
      },
    );
    await $('[data-testid="rename-history-resume"]').click();
    await $('[data-testid="rename-resume-confirm"]').click();
    await expect($('[data-testid="rename-panel"]')).toHaveText(expect.stringContaining('Reprise…'));
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        Reflect.apply(Reflect.get(bridge, 'hydrateLibrary'), bridge, [payload]);
      },
      {
        rootId,
        rootPath: '/synthetic/resume-root-b',
        total: 0,
        offset: 0,
        assets: [],
      },
    );
    await expect($('[data-testid="rename-panel"]')).not.toExist();
    await browser.pause(600);
    await expect($('[data-testid="rename-resume-complete"]')).not.toExist();
  });

  it('shows an exhaustive redacted report for a rename that needs attention', async () => {
    await showBalancedChrome();
    const rootId = '20000000-0000-4000-8000-000000000101';
    const operationId = '20000000-0000-4000-8000-000000000102';
    const firstAssetId = '20000000-0000-4000-8000-000000000103';
    const firstLocation = '20000000-0000-4000-8000-000000000104';
    const secondAssetId = '20000000-0000-4000-8000-000000000105';
    const secondLocation = '20000000-0000-4000-8000-000000000106';
    const makeReportAsset = (
      assetId: string,
      locationKey: string,
      layoutIndex: number,
      fileName: string,
    ) => ({
      assetId,
      locationKey,
      layoutIndex,
      rootId,
      relativePath: fileName,
      fileName,
      mediaType: 'image/png',
      width: 1_200,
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
    });
    await browser.execute(
      (payload) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
        Reflect.apply(Reflect.get(bridge, 'installRenameScenario'), bridge, [payload.rename]);
        Reflect.apply(Reflect.get(bridge, 'hydrateLibrary'), bridge, [payload.library]);
      },
      {
        library: {
          rootId,
          rootPath: '/synthetic/redacted-report',
          total: 2,
          offset: 0,
          assets: [
            makeReportAsset(firstAssetId, firstLocation, 0, 'avant-a.png'),
            makeReportAsset(secondAssetId, secondLocation, 1, 'avant-b.png'),
          ],
        },
        rename: {
          operations: [
            {
              operationId,
              rootId,
              kind: 'forward',
              parentOperationId: null,
              state: 'needsAttention',
              entryCount: 2,
              revision: '9',
              createdAtMs: '1000',
              updatedAtMs: '2000',
              availableAction: 'reviewRoot',
            },
          ],
          report: {
            operationId,
            rootId,
            state: 'needsAttention',
            revision: '9',
            updatedAtMs: '2000',
            attentionRequired: true,
            entryCount: 2,
            entries: [
              {
                entryIndex: 0,
                assetId: firstAssetId,
                locationKey: firstLocation,
                sourceName: 'avant-a.png',
                targetName: 'après-a.png',
                state: 'staged',
                updatedAtMs: '1900',
                attentionRequired: false,
              },
              {
                entryIndex: 1,
                assetId: secondAssetId,
                locationKey: secondLocation,
                sourceName: 'avant-b.png',
                targetName: 'après-b.png',
                state: 'needsAttention',
                updatedAtMs: '2000',
                attentionRequired: true,
              },
            ],
          },
        },
      },
    );
    await expect($('[data-testid="rename-history-attention"]')).toBeDisplayed();
    await $('[data-testid="rename-history-attention"]').click();
    await expect($('[data-testid="rename-report-count"]')).toHaveText('2');
    const firstRow = $('li[data-testid="rename-report-row"]:nth-of-type(1)');
    const secondRow = $('li[data-testid="rename-report-row"]:nth-of-type(2)');
    await expect(firstRow).toHaveText(expect.stringContaining('avant-a.png'));
    await expect(firstRow).toHaveText(expect.stringContaining('Mis en sûreté'));
    await expect(secondRow).toHaveText(expect.stringContaining('après-b.png'));
    await expect(secondRow).toHaveText(expect.stringContaining('À vérifier'));
    const panelText = await $('[data-testid="rename-panel"]').getText();
    expect(panelText).not.toContain('/synthetic/redacted-report');
    expect(panelText).not.toContain('.iv-stage');
    await $('[data-testid="rename-close"]').click();
  });
});
