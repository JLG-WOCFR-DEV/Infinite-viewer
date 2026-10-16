import { expect } from '@wdio/globals';

function filmstripSizes() {
  return browser.execute(() =>
    [...document.querySelectorAll('[data-testid="photo-filmstrip-item"]')].map((item) => {
      const rect = item.getBoundingClientRect();
      return {
        width: rect.width,
        height: rect.height,
        innerWidth: item.clientWidth,
        innerHeight: item.clientHeight,
      };
    }),
  );
}

export async function expectStableFilmstripSelection(): Promise<void> {
  const before = await filmstripSizes();
  expect(before.length).toBe(3);
  await $('[data-testid="photo-filmstrip-item"][data-layout-index="1"]').click();
  await expect($('[data-testid="photo-filmstrip-item"][data-layout-index="1"]')).toHaveAttribute(
    'data-selected',
    'true',
  );
  expect(await filmstripSizes()).toEqual(before);
  await browser.execute(() => {
    const item = document.querySelector('[data-testid="photo-filmstrip-item"][data-layout-index="1"]');
    if (!(item instanceof HTMLElement)) throw new Error('Missing filmstrip item');
    item.focus();
  });
  await browser.keys('ArrowRight');
  await expect($('[data-testid="photo-filmstrip-item"][data-layout-index="2"]')).toBeFocused();
  await expect($('[data-testid="photo-filmstrip-item"][data-layout-index="1"]')).toHaveAttribute(
    'data-selected',
    'true',
  );
  await browser.keys('Enter');
  await expect($('[data-testid="photo-filmstrip-item"][data-layout-index="2"]')).toHaveAttribute(
    'data-selected',
    'true',
  );
  expect(await filmstripSizes()).toEqual(before);
  await $('[data-testid="photo-filmstrip-item"][data-layout-index="0"]').click();
}

export async function expectDisabledPhotoNavigationDismissesTooltip(
  keyboardTooltip = false,
  activate?: () => Promise<void>,
): Promise<void> {
  await $('[data-testid="photo-filmstrip-item"][data-layout-index="1"]').click();
  const previous = $('[data-testid="focus-navigate-previous"]');
  if (keyboardTooltip) {
    // WebKit's native driver does not synthesize the same hover path as Chromium.
    // Enter keyboard modality before focusing the real tooltip trigger.
    await activate?.();
    await browser.keys('Tab');
    await browser.execute(() => {
      const trigger = document.querySelector('[data-testid="focus-navigate-previous"]');
      if (!(trigger instanceof HTMLElement)) throw new Error('Missing previous-photo control');
      trigger.focus();
    });
  } else {
    await previous.moveTo();
  }
  await expect(previous).toHaveAttribute('data-popup-open');
  await browser.execute(() => {
    const viewport = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(viewport instanceof HTMLElement)) throw new Error('Missing Photo viewport');
    viewport.focus();
  });
  await activate?.();
  await browser.keys('ArrowLeft');
  await expect($('[data-testid="focus-photo-position"]')).toHaveText('1 / 3');
  await expect(previous).toBeDisabled();
  await expect(previous).not.toHaveAttribute('data-popup-open');
  await activate?.();
  await browser.keys('Escape');
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
}

export async function expectPhotoLayout(): Promise<void> {
  const geometry = await browser.execute(() => {
    const root = document.querySelector('[data-testid="atlas-app"]');
    if (!root) throw new Error('Missing application');
    const rect = (id: string) => {
      const element = root.querySelector(`[data-testid="${id}"]`);
      if (!element) throw new Error(`Missing ${id}`);
      const { top, bottom, left, right, width, height } = element.getBoundingClientRect();
      return { top, bottom, left, right, width, height };
    };
    return {
      stage: rect('atlas-viewport'),
      footer: rect('photo-controls'),
      navigation: rect('photo-navigation'),
      strip: rect('photo-filmstrip'),
      context: rect('atlas-context-status'),
      workspace: rect('application-workspace'),
      items: [...document.querySelectorAll('[data-testid="photo-filmstrip-item"]')].map((item) => {
        const { top, bottom } = item.getBoundingClientRect();
        return { top, bottom };
      }),
      nextButtons: document.querySelectorAll('button[aria-label="Image suivante"]').length,
    };
  });
  expect(geometry.stage.height).toBeGreaterThan(200);
  expect(geometry.stage.bottom).toBeLessThanOrEqual(geometry.footer.top + 1);
  expect(geometry.navigation.bottom).toBeLessThanOrEqual(geometry.strip.top);
  expect(geometry.footer.bottom).toBeLessThanOrEqual(geometry.context.top + 1);
  expect(geometry.context.top).toBeGreaterThanOrEqual(geometry.workspace.bottom - 1);
  expect(geometry.navigation.left).toBeGreaterThanOrEqual(geometry.footer.left);
  expect(geometry.navigation.right).toBeLessThanOrEqual(geometry.footer.right);
  expect(geometry.items.length).toBeGreaterThan(0);
  for (const item of geometry.items) {
    expect(item.top).toBeGreaterThanOrEqual(geometry.strip.top);
    expect(item.bottom).toBeLessThanOrEqual(geometry.strip.bottom);
    expect(item.bottom).toBeLessThanOrEqual(geometry.context.top - 8);
  }
  expect(geometry.nextButtons).toBe(1);
}

export async function expectSlideshowPresentation(activate?: () => Promise<void>): Promise<void> {
  // The native driver has enough command latency for the three-image fixture to
  // finish before the geometry checks. Loop the fixture so only Escape stops it.
  await $('[data-testid="preferences-trigger"]').click();
  await $('[data-testid="preferences-tab-controls"]').click();
  const wrap = $('[data-testid="pref-wrap-folder"]');
  if ((await wrap.getAttribute('aria-checked')) !== 'true') await wrap.click();
  await $('[data-testid="preferences-done"]').click();
  const before = await browser.execute(() => ({
    preferences: localStorage.getItem('infinite-viewer.ui-preferences.v1'),
    width: document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect().width ?? 0,
  }));
  await $('[data-testid="slideshow-toggle"]').click();
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-inspect-immersive', 'true');
  await expect($('[data-testid="atlas-sidebar"]')).not.toBeDisplayed();
  await expect($('[data-testid="atlas-inspector"]')).not.toBeDisplayed();
  await expect($('[data-testid="atlas-toolbar"]')).not.toBeDisplayed();
  await expect($('[data-testid="atlas-status"]')).not.toBeDisplayed();
  await expect($('[data-testid="photo-filmstrip"]')).not.toExist();
  await expect($('[data-testid="spatial-view-dock"]')).not.toExist();
  await expect($('[data-testid="atlas-context-status"]')).not.toExist();
  await activate?.();
  await browser.execute(() => {
    const button = document.querySelector('[data-testid="slideshow-toggle"]');
    if (!(button instanceof HTMLElement)) throw new Error('Missing slideshow control');
    button.focus();
  });
  await browser.waitUntil(() =>
    browser.execute(() => {
      const footer = document.querySelector('[data-testid="photo-controls"]');
      return footer !== null && Number(getComputedStyle(footer).opacity) === 1;
    }),
  );
  const playing = await browser.execute(() => ({
    preferences: localStorage.getItem('infinite-viewer.ui-preferences.v1'),
    width: document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect().width ?? 0,
  }));
  expect(playing.width).toBeGreaterThan(before.width + 200);
  expect(playing.preferences).toBe(before.preferences);
  // Exercise the real tooltip dismissal path, which must not swallow Escape.
  await $('[data-testid="slideshow-toggle"]').moveTo();
  await expect($('[data-testid="slideshow-toggle"]')).toHaveAttribute('data-popup-open');
  await activate?.();
  await browser.keys('Escape');
  await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-inspect-immersive', 'false');
  await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
  await expect($('[data-testid="atlas-sidebar"]')).toBeDisplayed();
  await expect($('[data-testid="atlas-inspector"]')).toBeDisplayed();
  await expect($('[data-testid="photo-filmstrip"]')).toBeDisplayed();
  expect(await browser.execute(() => localStorage.getItem('infinite-viewer.ui-preferences.v1'))).toBe(
    before.preferences,
  );
  await expectPhotoLayout();
}
