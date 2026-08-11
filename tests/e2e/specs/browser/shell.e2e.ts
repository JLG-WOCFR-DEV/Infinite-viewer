import { AxeBuilder } from '@axe-core/webdriverio';
import { expect } from '@wdio/globals';

describe('Infinite Viewer browser shell', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
  });

  it('renders the stable application landmarks', async () => {
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-sidebar"]')).toExist();
    await expect($('[data-testid="atlas-viewport"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-inspector"]')).toExist();
    await expect($('[data-testid="atlas-status"]')).toBeDisplayed();
  });

  it('switches Grid and Canvas deterministically', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await $('[data-testid="layout-grid"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'grid');
  });

  it('keeps resting chrome flat and reserves fill for active state', async () => {
    const restingChrome = await browser.execute(() => {
      const selectors = [
        '[data-testid="atlas-toolbar"]',
        '[data-testid="layout-switcher"]',
        '[data-testid="command-palette-trigger"]',
        '[data-testid="app-mark"]',
        '[data-testid="atlas-sidebar"]',
        '[data-testid="atlas-inspector"]',
        '[data-testid="atlas-status"]',
      ];
      return selectors.map((selector) => {
        const element = document.querySelector(selector);
        if (!(element instanceof HTMLElement)) throw new TypeError(`Missing ${selector}`);
        const style = getComputedStyle(element);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
      });
    });
    expect(
      restingChrome.every(
        ({ backgroundColor }) => backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent',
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
    const paletteSurfaces = await browser.execute(() => {
      const palette = document.querySelector('[data-testid="command-palette"]');
      const header = palette?.querySelector('div');
      if (!(palette instanceof HTMLElement) || !(header instanceof HTMLElement)) {
        throw new TypeError('Missing command palette surface');
      }
      const controls = [...palette.querySelectorAll('button')].map((button) => {
        const style = getComputedStyle(button);
        return { backgroundColor: style.backgroundColor, borderWidth: style.borderWidth };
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
    expect(
      paletteSurfaces.controls.every(
        ({ backgroundColor, borderWidth }) =>
          (backgroundColor === 'rgba(0, 0, 0, 0)' || backgroundColor === 'transparent') &&
          borderWidth === '0px',
      ),
    ).toBe(true);
    await browser.keys('Escape');
  });

  it('opens and filters the command palette', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const input = $('[data-testid="command-palette-input"]');
    await input.setValue('Canvas');
    await expect($('button*=Passer en canvas')).toBeDisplayed();
  });

  it('explains how to enable library search when no folder is indexed', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await $('[data-testid="command-palette-input"]').setValue('bretagne');
    const results = $('[data-testid="library-search-results"]');
    await expect(results).toBeDisplayed();
    await expect(results).toHaveText(expect.stringContaining('Ajoutez d’abord un dossier'));
  });

  it('supports the keyboard command-palette path and escape dismissal', async () => {
    await browser.keys(['Control', 'k']);
    const palette = $('[data-testid="command-palette"]');
    await expect(palette).toBeDisplayed();
    await expect(palette).toHaveAttribute('role', 'dialog');
    await browser.keys('Escape');
    await expect(palette).not.toBeDisplayed();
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
    await $('[data-testid="theme-toggle"]').click();
    await expect(app).not.toHaveAttribute('data-theme', before);
    const results = await new AxeBuilder({ client: browser })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(results.violations).toEqual([]);
  });

  it('previews and confirms a flat, location-scoped batch rename', async () => {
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
            executionDelayMs: 250,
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
    await browser.keys(['Control', 'k']);
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();

    const surfaces = await browser.execute(() => {
      const renamePanel = document.querySelector('[data-testid="rename-panel"]');
      if (!(renamePanel instanceof HTMLElement)) throw new TypeError('Missing rename panel');
      const panelBackground = getComputedStyle(renamePanel).backgroundColor;
      const buttonBackgrounds = [...renamePanel.querySelectorAll('button')].map(
        (button) => getComputedStyle(button).backgroundColor,
      );
      const activeBackgrounds = [
        ...document.querySelectorAll('[aria-current="page"], [aria-pressed="true"]'),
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

    await confirm.click();
    await expect($('[data-testid="open-folder"]')).toBeDisabled();
    await expect($('[data-testid="rename-complete"]')).toHaveText(
      expect.stringContaining('1 fichier renommé'),
    );
    await expect($('[data-testid="rename-panel"]')).not.toHaveText(
      expect.stringContaining('Rouvrez le dossier'),
    );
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
});
