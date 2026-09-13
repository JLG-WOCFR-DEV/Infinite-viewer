import { expect } from '@wdio/globals';

import { registerKeyboardOwnershipTests, showBalancedChrome } from '../../keyboard-ownership-support';

registerKeyboardOwnershipTests(async () => {
  await browser.url('/');
  await $('[data-testid="atlas-app"]').waitForDisplayed();
  await showBalancedChrome();
  await browser.waitUntil(() => browser.execute(() => Boolean(Reflect.get(window, 'infiniteViewerE2E'))));
  await browser.execute(() => {
    const rootId = '00000000-0000-4000-8000-000000000091';
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const hydrate = Reflect.get(bridge ?? {}, 'hydrateLibrary');
    if (typeof hydrate !== 'function') throw new TypeError('Missing library hydration bridge');
    Reflect.apply(hydrate, bridge, [
      {
        rootId,
        rootPath: 'Keyboard fixture',
        total: 1,
        offset: 0,
        assets: [
          {
            rootId,
            assetId: '00000000-0000-4000-8000-000000000092',
            locationKey: '00000000-0000-4000-8000-000000000093',
            layoutIndex: 0,
            relativePath: 'keyboard.png',
            fileName: 'keyboard.png',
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
          },
        ],
      },
    ]);
  });
  await expect($('[data-testid="inspector-name"]')).toHaveText('keyboard.png');
});
