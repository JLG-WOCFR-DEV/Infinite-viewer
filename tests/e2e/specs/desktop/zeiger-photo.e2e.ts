import { expect } from '@wdio/globals';
import { join } from 'node:path';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { syntheticApng, readSyntheticPng } from '../../synthetic-animation-fixture';

import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import { showBalancedChrome } from '../../viewer-ui-support';

async function focusPhoto(): Promise<void> {
  await browser.execute(() => {
    const viewport = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(viewport instanceof HTMLElement)) throw new Error('Photo viewport missing');
    viewport.focus();
  });
}

// The embedded WebDriver dispatches synthetic keys without WebKit's range default action.
// Exercise the real input event boundary; buttons and Photo shortcuts use WebDriver input.
async function changeRange(testId: string, value: number): Promise<void> {
  await browser.execute(
    (id, next) => {
      const input = document.querySelector(`[data-testid="${id}"]`);
      if (!(input instanceof HTMLInputElement) || input.disabled) throw new Error('Range input unavailable');
      const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
      if (!descriptor?.set) throw new Error('Native input setter unavailable');
      descriptor.set.call(input, String(next));
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new Event('change', { bubbles: true }));
    },
    testId,
    value,
  );
}

async function scrollControl(testId: string): Promise<void> {
  // Avoid WebDriver's animation-frame wait, which WebKit can suspend during native presentation.
  await browser.execute((id) => {
    const control = document.querySelector(`[data-testid="${id}"]`);
    if (!(control instanceof HTMLElement)) throw new Error('Control unavailable');
    control.scrollIntoView({ block: 'center', behavior: 'instant' });
  }, testId);
}

async function cameraState(): Promise<{ log2Zoom: number; worldCenter: number[]; animating: boolean }> {
  return browser.tauri.execute(async ({ core }) => {
    const state = await core.invoke('viewport_apply_input', { batch: { events: [] } });
    if (!state || typeof state !== 'object') throw new TypeError('Missing camera state');
    const center = Reflect.get(state, 'worldCenter');
    if (!Array.isArray(center) || center.length !== 2) throw new TypeError('Invalid camera center');
    return {
      log2Zoom: Number(Reflect.get(state, 'log2Zoom')),
      worldCenter: center.map(Number),
      animating: Boolean(Reflect.get(state, 'animating')),
    };
  });
}

async function waitForSettledCamera(): Promise<void> {
  let previous: Awaited<ReturnType<typeof cameraState>> | undefined;
  await browser.waitUntil(
    async () => {
      const current = await cameraState();
      const stable =
        previous &&
        !current.animating &&
        !previous.animating &&
        Math.abs(current.log2Zoom - previous.log2Zoom) < 0.0001 &&
        current.worldCenter.every(
          (value, index) => Math.abs(value - (previous?.worldCenter[index] ?? value)) < 0.0001,
        );
      previous = current;
      return Boolean(stable);
    },
    { interval: 100, timeout: 10_000, timeoutMsg: 'Photo camera did not settle' },
  );
}

describe('native Photo commands inspired by Zeiger', () => {
  it('fills the native viewport, navigates in Fill, pans and returns from image-only', async function () {
    this.timeout(180_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await activateDesktopE2EApp();
    await showBalancedChrome();
    const samples = $('[data-testid="atlas-empty-open-samples"]');
    if (await samples.isExisting()) await samples.click();
    await $('[data-testid="layout-focus"]').click();
    const app = $('[data-testid="atlas-app"]');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fit');
    await browser.waitUntil(
      async () => {
        const preview = await browser.tauri.execute(async ({ core }) => {
          const value = await core.invoke('viewport_displayed_preview');
          return Number(Reflect.get(value ?? {}, 'residentWidth'));
        });
        return preview > 0;
      },
      { timeout: 45_000 },
    );
    await browser.tauri.execute(async ({ core }) => {
      await core.invoke('viewport_e2e_present');
    });
    await waitForSettledCamera();
    const fit = (await cameraState()).log2Zoom;
    await $('[data-testid="focus-fill"]').click();
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await browser.waitUntil(async () => (await cameraState()).log2Zoom > fit + 0.01);
    await waitForSettledCamera();
    const firstCenter = (await cameraState()).worldCenter;
    await focusPhoto();
    await browser.keys('ArrowRight');
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 3');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await browser.waitUntil(async () =>
      (await cameraState()).worldCenter.some(
        (value, index) => Math.abs(value - (firstCenter[index] ?? value)) > 0.01,
      ),
    );
    await waitForSettledCamera();
    const worldBefore = (await cameraState()).worldCenter;
    await browser.keys(['Alt', 'ArrowRight', 'NULL']);
    await browser.waitUntil(async () => {
      const worldAfter = (await cameraState()).worldCenter;
      return Math.abs((worldAfter[0] ?? 0) - (worldBefore[0] ?? 0)) > 0.01;
    });
    await expect($('[data-testid="focus-photo-position"]')).toHaveText('2 / 3');
    await browser.keys('h');
    await expect($('[data-testid="atlas-toolbar"]')).not.toBeDisplayed();
    await browser.keys('Escape');
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await expect(app).toHaveAttribute('data-focus-inspect', 'fill');
    await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'zeiger-photo-fill.png'));
    const color = await browser.tauri.execute(async ({ core }) => {
      const viewport = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(viewport instanceof HTMLElement)) throw new Error('Photo viewport missing');
      const bounds = viewport.getBoundingClientRect();
      return core.invoke('viewport_read_color', { payload: { x: bounds.width / 2, y: bounds.height / 2 } });
    });
    expect(Reflect.get(color ?? {}, 'hex')).toMatch(/^#[0-9A-F]{6}$/u);
    expect(Reflect.get(color ?? {}, 'rgb')).toMatch(/^rgb\(\d+, \d+, \d+\)$/u);
    const displayed = await browser.tauri.execute(({ core }) => core.invoke('viewport_displayed_preview'));
    const sourceComplete =
      Number(Reflect.get(color ?? {}, 'sampleWidth')) >=
        Number(Reflect.get(displayed ?? {}, 'sourceWidth')) &&
      Number(Reflect.get(color ?? {}, 'sampleHeight')) >=
        Number(Reflect.get(displayed ?? {}, 'sourceHeight'));
    expect(Reflect.get(color ?? {}, 'sourceComplete')).toBe(sourceComplete);
    expect(Reflect.get(color ?? {}, 'pixels')).toBeUndefined();
    expect(Reflect.get(color ?? {}, 'base64')).toBeUndefined();
    await browser.keys('g');
    await expect($('[data-testid="focus-pixel-grid"]')).toHaveAttribute('aria-pressed', 'true');
    await browser.keys('p');
    await expect($('[data-testid="photo-pixel-inspection"]')).toBeDisplayed();
    await $('[data-testid="atlas-viewport"] [role="listbox"]').click({ x: 0, y: 0 });
    await expect($('[data-testid="photo-color-value"]')).toHaveText(/#[0-9A-F]{6}/u);
    await expect($('[data-testid="photo-color-precision"]')).toHaveText(
      sourceComplete ? /Pixels source/u : /Aperçu réduit/u,
    );
    await browser.keys('Escape');
    await expect(app).toHaveAttribute('data-layout-mode', 'focus');
    await browser.keys('?');
    await expect($('[data-testid="shortcut-help"]')).toHaveText(/Raccourcis · Photo/u);
    await browser.keys('Escape');
    await browser.keys('F2');
    await expect($('[data-testid="rename-template"]')).toBeDisplayed();
    await $('[data-testid="rename-close"]').click();
    await focusPhoto();
    await browser.keys(['Shift', 'c', 'NULL']);
    await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
    await browser.keys('Escape');
  });
  it('copies native image, filename and Finder file references and restores the clipboard', async function () {
    this.timeout(180_000);
    const snapshot = await browser.tauri.execute(async ({ core }) => {
      const value = await core.invoke('viewport_displayed_preview');
      return {
        assetId: String(Reflect.get(value ?? {}, 'assetId')),
        locationKey: String(Reflect.get(value ?? {}, 'itemId')),
        width: Number(Reflect.get(value ?? {}, 'sourceWidth')),
        height: Number(Reflect.get(value ?? {}, 'sourceHeight')),
      };
    });
    const payload = { assetId: snapshot.assetId, locationKey: snapshot.locationKey };
    await browser.tauri.execute(async ({ core }, selection) => {
      await core.invoke('photo_e2e_clipboard', { payload: selection, operation: 'save' });
    }, payload);
    try {
      /* oxlint-disable no-await-in-loop -- The OS clipboard is shared; each write must finish and be inspected before the next write. */
      for (const [action, confirmation] of [
        ['copyName', 'Nom copié'],
        ['copyFile', 'Fichier copié'],
        ['copyImage', 'Image copiée'],
      ] as const) {
        await focusPhoto();
        await browser.keys(['Shift', 'F10', 'NULL']);
        await expect($('[data-testid="photo-context-menu"]')).toBeDisplayed();
        await $(`[data-testid="photo-action-${action}"]`).click();
        await browser.waitUntil(
          async () => (await $('[data-testid="photo-file-action-status"]').getText()) === confirmation,
          { timeout: 60_000 },
        );
        const observation = await browser.tauri.execute(
          async ({ core }, selection) =>
            core.invoke('photo_e2e_clipboard', { payload: selection, operation: 'observe' }),
          payload,
        );
        if (!observation || typeof observation !== 'object') throw new Error('Clipboard observation missing');
        if (action === 'copyName') expect(Reflect.get(observation, 'nameMatches')).toBe(true);
        if (action === 'copyFile') expect(Reflect.get(observation, 'fileMatches')).toBe(true);
        if (action === 'copyImage') {
          expect(Reflect.get(observation, 'imageWidth')).toBe(snapshot.width);
          expect(Reflect.get(observation, 'imageHeight')).toBe(snapshot.height);
        }
        expect(JSON.stringify(observation)).not.toMatch(/pixels|base64|mappingName|file:\/\//u);
      }
      /* oxlint-enable no-await-in-loop */
    } finally {
      await browser.tauri.execute(async ({ core }, selection) => {
        await core.invoke('photo_e2e_clipboard', { payload: selection, operation: 'restore' });
      }, payload);
    }
  });
  it('plays APNG natively, selects a frame, saves color and exports the displayed copy', async function () {
    this.timeout(180_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await activateDesktopE2EApp();
    await showBalancedChrome();
    const directory = await mkdtemp(join(tmpdir(), 'infinite-viewer-animation-e2e-'));
    const source = join(directory, 'animated.png');
    const copy = join(directory, 'export.png');
    const croppedCopy = join(directory, 'cropped.png');
    const original = syntheticApng();
    await writeFile(source, original);
    try {
      await browser.tauri.execute(
        async ({ core }, path) => core.invoke('viewer_e2e_open_path', { path }),
        source,
      );
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await $('[data-testid="photo-playback"]').waitForDisplayed({ timeout: 60_000 });
      const automaticallyStarted = await browser.tauri.execute(({ core }) =>
        core.invoke('photo_playback_action', { action: 'snapshot', value: null }),
      );
      expect(Reflect.get(automaticallyStarted ?? {}, 'frames')).toBe(2);
      await $('[data-testid="photo-playback-toggle"]').click({ x: 0, y: 0 });
      await expect($('[data-testid="photo-playback-toggle"]')).toHaveText('Lire');
      await changeRange('photo-playback-frame', 1);
      await expect($('[data-testid="photo-playback-position"]')).toHaveText('2 / 2');
      await browser.execute(() => {
        const speed = document.querySelector('[data-testid="photo-playback-speed"]');
        if (!(speed instanceof HTMLSelectElement)) throw new Error('Playback speed unavailable');
        speed.value = '0.5';
        speed.dispatchEvent(new Event('change', { bubbles: true }));
      });
      await expect($('[data-testid="photo-playback-speed"]')).toHaveValue('0.5');
      const playback = await browser.tauri.execute(({ core }) =>
        core.invoke('photo_playback_action', { action: 'snapshot', value: null }),
      );
      expect(Reflect.get(playback ?? {}, 'speed')).toBe(0.5);
      await focusPhoto();
      await browser.keys(' ');
      await expect($('[data-testid="photo-playback-toggle"]')).toHaveText('Pause');
      await browser.keys(' ');
      await expect($('[data-testid="photo-playback-toggle"]')).toHaveText('Lire');
      await changeRange('photo-playback-frame', 1);
      await expect($('[data-testid="photo-playback-position"]')).toHaveText('2 / 2');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_e2e_mark_device_lost');
        await core.invoke('viewport_e2e_emit_resume');
      });
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) => {
            await core.invoke('viewport_e2e_present');
            return core.invoke('viewport_displayed_preview');
          });
          return Reflect.get(snapshot ?? {}, 'residentWidth') === 3;
        },
        { timeout: 15_000, timeoutMsg: 'Animation frame was not restored after device recovery' },
      );
      await expect($('[data-testid="photo-playback-position"]')).toHaveText('2 / 2');
      await focusPhoto();
      await browser.keys('h');
      await expect($('[data-testid="photo-playback"]')).not.toBeDisplayed();
      await browser.keys('Escape');
      await expect($('[data-testid="photo-playback"]')).toBeDisplayed();
      const selection = await browser.tauri.execute(async ({ core }) => {
        const value = await core.invoke('viewport_displayed_preview');
        return {
          assetId: String(Reflect.get(value ?? {}, 'assetId')),
          locationKey: String(Reflect.get(value ?? {}, 'itemId')),
        };
      });
      await scrollControl('photo-edit-exposure');
      await $('[data-testid="photo-edit-exposure"]').waitForDisplayed();
      await $('[data-testid="photo-edit-exposure"]').waitForEnabled();
      await changeRange('photo-edit-exposure', 4000);
      await changeRange('photo-edit-saturation', 0);
      await scrollControl('photo-edit-save');
      await $('[data-testid="photo-edit-save"]').waitForDisplayed();
      await $('[data-testid="photo-edit-save"]').click({ x: 0, y: 0 });
      await expect($('[data-testid="photo-edit-status"]')).toHaveText('Réglages enregistrés');
      const saved = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('photo_edit_read', { payload }),
        selection,
      );
      expect(saved).toEqual([4000, 1000, 0]);
      await browser.tauri.execute(
        async ({ core }, { payload, destination }) =>
          core.invoke('photo_e2e_export_copy', { payload, destination }),
        { payload: selection, destination: copy },
      );
      const exported = readSyntheticPng(await readFile(copy));
      expect([exported.width, exported.height]).toEqual([3, 2]);
      expect(exported.rgba[0]).toBe(exported.rgba[1]);
      expect(exported.rgba[1]).toBe(exported.rgba[2]);
      expect(exported.rgba[3]).toBe(128);
      await scrollControl('geometry-rotate-right');
      await $('[data-testid="geometry-rotate-right"]').click({ x: 0, y: 0 });
      await browser.waitUntil(async () => {
        const page = await browser.tauri.execute(({ core }) => core.invoke('viewer_snapshot'));
        return Reflect.get(Reflect.get(page ?? {}, 'items')[0], 'quarterTurns') === 1;
      });
      await focusPhoto();
      await browser.keys(['Shift', 'c', 'NULL']);
      const square = $('[data-testid="geometry-crop-1:1"]');
      await scrollControl('geometry-crop-1:1');
      await square.click({ x: 0, y: 0 });
      await $('[data-testid="geometry-crop-apply"]').click({ x: 0, y: 0 });
      await browser.waitUntil(async () => {
        const page = await browser.tauri.execute(({ core }) => core.invoke('viewer_snapshot'));
        return Reflect.get(Reflect.get(page ?? {}, 'items')[0], 'crop') !== null;
      });
      await browser.tauri.execute(
        async ({ core }, { payload, destination }) =>
          core.invoke('photo_e2e_export_copy', { payload, destination }),
        { payload: selection, destination: croppedCopy },
      );
      const cropped = readSyntheticPng(await readFile(croppedCopy));
      expect([cropped.width, cropped.height]).toEqual([2, 2]);
      expect(cropped.rgba[3]).toBe(128);
      expect(await readFile(source)).toEqual(original);
      await browser.saveScreenshot(join(desktopArtifactRoot, 'screenshots', 'zeiger-animation-controls.png'));
      const reopened = await browser.tauri.execute(async ({ core }, path) => {
        const page = await core.invoke('viewer_e2e_open_path', { path });
        const asset = Reflect.get(page ?? {}, 'items')[0];
        const payload = { assetId: asset.assetId, locationKey: asset.locationKey };
        return { payload, color: await core.invoke('photo_edit_read', { payload }) };
      }, source);
      expect(reopened.payload.assetId).not.toBe(selection.assetId);
      expect(reopened.color).toEqual([4000, 1000, 0]);
      await browser.tauri.execute(async ({ core }, payload) => {
        await core.invoke('photo_edit_save', { payload, color: [0, 1000, 1000] });
      }, reopened.payload);
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
});
