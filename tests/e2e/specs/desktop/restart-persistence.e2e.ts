import { expect } from '@wdio/globals';
import { readFile, writeFile } from 'node:fs/promises';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';
import { showBalancedChrome } from '../../viewer-ui-support';

interface RestartState {
  readonly processId: number;
  readonly rootId: string;
  readonly asset: Record<string, unknown>;
}

function decodeRestartState(value: unknown): RestartState {
  if (typeof value !== 'object' || value === null) throw new TypeError('Restart state is malformed');
  const parsedProcessId = Reflect.get(value, 'processId');
  const rootId = Reflect.get(value, 'rootId');
  const asset = Reflect.get(value, 'asset');
  if (
    typeof parsedProcessId !== 'number' ||
    typeof rootId !== 'string' ||
    typeof asset !== 'object' ||
    asset === null ||
    Array.isArray(asset)
  ) {
    throw new TypeError('Restart state is malformed');
  }
  return { processId: parsedProcessId, rootId, asset };
}

function restartAssetSnapshot(value: unknown): Record<string, unknown> {
  if (typeof value !== 'object' || value === null) throw new TypeError('Restart asset is malformed');
  return {
    assetId: Reflect.get(value, 'assetId'),
    locationKey: Reflect.get(value, 'locationKey'),
    fileName: Reflect.get(value, 'fileName'),
    rating: Reflect.get(value, 'rating'),
    favorite: Reflect.get(value, 'favorite'),
    label: Reflect.get(value, 'label'),
    quarterTurns: Reflect.get(value, 'quarterTurns'),
    straightenDegrees: Reflect.get(value, 'straightenDegrees'),
    geometryRevision: Reflect.get(value, 'geometryRevision'),
    crop: Reflect.get(value, 'crop'),
  };
}

const phase = process.env['INFINITE_VIEWER_RESTART_PHASE'];
const libraryPath = process.env['INFINITE_VIEWER_RESTART_LIBRARY'];
const statePath = process.env['INFINITE_VIEWER_RESTART_STATE'];
if ((phase !== 'seed' && phase !== 'verify') || !libraryPath || !statePath) {
  throw new Error('Desktop restart E2E requires an explicit phase, library path, and state path.');
}

async function processId(): Promise<number> {
  return Number(await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')));
}

async function waitForNativeInstance(): Promise<void> {
  await browser.waitUntil(
    async () => {
      const snapshot = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_benchmark_snapshot'),
      );
      return Number(Reflect.get(snapshot ?? {}, 'instanceCount')) === 1;
    },
    { timeout: 15_000, timeoutMsg: 'restored native viewport did not expose one instance' },
  );
}

async function waitForNativeSceneLocation(expectedLocationKey: string): Promise<void> {
  await browser.waitUntil(
    async () => {
      const snapshot = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_visibility_snapshot'),
      );
      const visibleItemIds = Reflect.get(snapshot ?? {}, 'visibleItemIds');
      return (
        Number(Reflect.get(snapshot ?? {}, 'sceneRevision')) > 0 &&
        Array.isArray(visibleItemIds) &&
        visibleItemIds.includes(expectedLocationKey)
      );
    },
    { timeout: 15_000, timeoutMsg: `native viewport never received scene item ${expectedLocationKey}` },
  );
}

async function chosenSourceIds(): Promise<string[]> {
  return browser.tauri.execute(async ({ core }) => {
    const sources = await core.invoke('library_list_chosen_sources');
    if (!Array.isArray(sources)) throw new TypeError('Chosen sources are malformed');
    return sources.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
  });
}

async function waitForCanonicalWorker(): Promise<void> {
  await browser.waitUntil(
    async () => {
      const status = await browser.tauri.execute(async ({ core }) => core.invoke('media_worker_status'));
      return (
        typeof status === 'object' &&
        status !== null &&
        Reflect.get(status, 'available') === true &&
        ['ready', 'busy'].includes(String(Reflect.get(status, 'health')))
      );
    },
    { timeout: 15_000, timeoutMsg: 'canonical media worker did not become available' },
  );
}

describe(`Infinite Viewer native restart persistence (${phase})`, () => {
  if (phase === 'seed') {
    it('persists classification and geometry before the process exits', async () => {
      await waitForCanonicalWorker();
      await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
      await activateDesktopE2EApp();
      await $('[data-testid="preferences-trigger"]').click();
      await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();
      await $('[data-testid="preferences-tab-interface"]').click();
      await $('[data-testid="preferences-preset-balanced"]').click();
      await expect($('[data-testid="preferences-preset-balanced"]')).toHaveAttribute('aria-pressed', 'true');
      await $('[data-testid="preferences-done"]').click();
      await expect($('[data-testid="preferences-panel"]')).not.toBeDisplayed();
      const inspector = $('[data-testid="atlas-inspector"]');
      if (!(await inspector.isDisplayed())) {
        await $('[data-testid="inspector-toggle"]').click();
      }
      await inspector.waitForDisplayed({ timeout: 5_000 });
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) throw new TypeError('Restart fixture is missing');
        const offset = Reflect.get(page ?? {}, 'offset');
        const total = Reflect.get(page ?? {}, 'total');
        if (!Number.isInteger(offset) || offset < 0 || !Number.isInteger(total) || total < 0) {
          throw new TypeError('Restart browse page has invalid pagination metadata');
        }
        return { rootId, offset, total, assets };
      }, libraryPath);

      await browser.tauri.execute(
        ({ core }, rootId) => core.invoke('library_choose_catalog_sources', { sourceIds: [rootId] }),
        scan.rootId,
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          Reflect.apply(hydrateLibrary, bridge, [payload]);
        },
        { ...scan, rootPath: 'library' },
      );
      const locationKey = Reflect.get(scan.assets[0] ?? {}, 'locationKey');
      if (typeof locationKey !== 'string') throw new TypeError('Restart fixture has no location key');
      await waitForNativeSceneLocation(locationKey);
      await expect($('[data-testid="inspector-name"]')).toHaveText('restart.png');
      await $('[data-testid="inspector-rating-5"]').click();
      await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
      if ((await $('[data-testid="inspector-favorite"]').getAttribute('aria-pressed')) !== 'true') {
        await $('[data-testid="inspector-favorite"]').click();
      }
      await expect($('[data-testid="inspector-favorite"]')).toHaveAttribute('aria-pressed', 'true');
      if ((await $('[data-testid="inspector-label-red"]').getAttribute('aria-pressed')) !== 'true') {
        await $('[data-testid="inspector-label-red"]').click();
      }
      await expect($('[data-testid="inspector-label-red"]')).toHaveAttribute('aria-pressed', 'true');
      const initialQuarterTurns = Number(Reflect.get(scan.assets[0] ?? {}, 'quarterTurns'));
      const rotations = (1 - initialQuarterTurns + 4) % 4;
      for (let index = 0; index < rotations; index += 1) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Native geometry mutations must settle in order.
        await $('[data-testid="geometry-rotate-right"]').click();
      }
      await expect($('[data-testid="inspector-rotation-value"]')).toHaveText('90°');
      await $('[data-testid="geometry-crop-free"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
      await $('[data-testid="geometry-crop-apply"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).not.toExist();

      const persisted = await browser.tauri.execute(async ({ core }, rootId) => {
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1)
          throw new TypeError('Persisted fixture is missing');
        return assets[0];
      }, scan.rootId);
      expect(await chosenSourceIds()).toEqual([scan.rootId]);
      const persistedSnapshot = restartAssetSnapshot(persisted);
      expect(persistedSnapshot).toMatchObject({
        fileName: 'restart.png',
        rating: 5,
        favorite: true,
        label: 'red',
        quarterTurns: 1,
        crop: { x: 0, y: 0, width: 1, height: 1 },
      });
      const seedProcessId = await processId();
      expect(Number.isInteger(seedProcessId)).toBe(true);
      await writeFile(
        statePath,
        JSON.stringify({ processId: seedProcessId, rootId: scan.rootId, asset: persistedSnapshot }),
      );
    });
  } else {
    it('rehydrates the exact state in a newly launched native process', async () => {
      await waitForCanonicalWorker();
      const parsedState: unknown = JSON.parse(await readFile(statePath, 'utf8'));
      const state = decodeRestartState(parsedState);
      await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
      await activateDesktopE2EApp();
      const verifyProcessId = await processId();
      expect(Number.isInteger(verifyProcessId)).toBe(true);
      expect(verifyProcessId).not.toBe(state.processId);
      await expect($('[data-testid="atlas-empty-open-folder"]')).toBeDisplayed();
      await expect($('[data-testid="inspector-name"]')).not.toExist();
      expect(await chosenSourceIds()).toEqual([state.rootId]);
      await showBalancedChrome();
      const recent = $(`[data-testid="library-source-${state.rootId}"]`);
      await recent.waitForDisplayed({ timeout: 15_000 });
      await recent.click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('restart.png');
      await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
      await expect($('[data-testid="inspector-favorite"]')).toHaveAttribute('aria-pressed', 'true');
      await expect($('[data-testid="inspector-label-red"]')).toHaveAttribute('aria-pressed', 'true');
      await expect($('[data-testid="inspector-rotation-value"]')).toHaveText('90°');
      const restored = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_open_last_library', { limit: 1 }),
      );
      const restoredAssets = Reflect.get(restored ?? {}, 'assets');
      if (!Array.isArray(restoredAssets) || restoredAssets.length !== 1) {
        throw new TypeError('Restored fixture is missing');
      }
      expect(Reflect.get(restored ?? {}, 'rootId')).toBe(state.rootId);
      expect(restartAssetSnapshot(restoredAssets[0])).toEqual(state.asset);
      const locationKey = Reflect.get(state.asset, 'locationKey');
      if (typeof locationKey !== 'string') throw new TypeError('Restart fixture has no location key');
      await waitForNativeSceneLocation(locationKey);
      await waitForNativeInstance();
      await writeFile(statePath, JSON.stringify({ ...state, processId: verifyProcessId }));
    });
  }
});
