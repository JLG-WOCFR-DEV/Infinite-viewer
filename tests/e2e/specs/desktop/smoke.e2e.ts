import { expect } from '@wdio/globals';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';
import { chooseViewerOption, expandBrowseFilters } from '../../viewer-ui-support';
import { mkdir, mkdtemp, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

interface WorkerStatus {
  readonly available: boolean;
  readonly health: string;
  readonly workerGeneration: number;
}

interface BenchmarkSnapshot {
  readonly frameSampleCount: number;
  readonly frameCpuP50Ms: number;
  readonly frameCpuP95Ms: number;
  readonly frameCpuP99Ms: number;
  readonly frameCpuMaxMs: number;
}

interface SearchPage {
  readonly rootId: string;
  readonly query: string;
  readonly offset: number;
  readonly total: number;
  readonly assets: ReadonlyArray<unknown>;
}

interface ScanProgress {
  readonly scanId: string;
  readonly processedCount: number;
  readonly totalCount: number;
  readonly committedCount: number;
  readonly recoveredFromScanId: string | null;
  readonly completed: boolean;
}

function isWorkerStatus(value: unknown): value is WorkerStatus {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'available') === 'boolean' &&
    typeof Reflect.get(value, 'health') === 'string' &&
    typeof Reflect.get(value, 'workerGeneration') === 'number'
  );
}

function isBenchmarkSnapshot(value: unknown): value is BenchmarkSnapshot {
  if (typeof value !== 'object' || value === null) return false;
  return ['frameSampleCount', 'frameCpuP50Ms', 'frameCpuP95Ms', 'frameCpuP99Ms', 'frameCpuMaxMs'].every(
    (key) => typeof Reflect.get(value, key) === 'number',
  );
}

function isSearchPage(value: unknown): value is SearchPage {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'rootId') === 'string' &&
    typeof Reflect.get(value, 'query') === 'string' &&
    typeof Reflect.get(value, 'offset') === 'number' &&
    typeof Reflect.get(value, 'total') === 'number' &&
    Array.isArray(Reflect.get(value, 'assets'))
  );
}

function isScanProgress(value: unknown): value is ScanProgress {
  if (typeof value !== 'object' || value === null) return false;
  return (
    typeof Reflect.get(value, 'scanId') === 'string' &&
    typeof Reflect.get(value, 'processedCount') === 'number' &&
    typeof Reflect.get(value, 'totalCount') === 'number' &&
    typeof Reflect.get(value, 'committedCount') === 'number' &&
    (Reflect.get(value, 'recoveredFromScanId') === null ||
      typeof Reflect.get(value, 'recoveredFromScanId') === 'string') &&
    typeof Reflect.get(value, 'completed') === 'boolean'
  );
}

async function writeTinyPngCorpus(root: string, count: number): Promise<void> {
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );
  const batchSize = 256;
  for (let offset = 0; offset < count; offset += batchSize) {
    const end = Math.min(offset + batchSize, count);
    // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded batches avoid opening 10k files concurrently on Windows.
    await Promise.all(
      Array.from({ length: end - offset }, (_, index) => {
        const sequence = offset + index;
        return writeFile(join(root, `image-${sequence.toString().padStart(5, '0')}.png`), png);
      }),
    );
  }
}

async function waitForNativeInstanceCount(expected: number): Promise<unknown> {
  return browser.tauri.execute(async ({ core }, target) => {
    const deadline = Date.now() + 5_000;
    let lastSnapshot: unknown = null;
    while (Date.now() < deadline) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- The native renderer owns the asynchronous React-to-Rust transition.
      lastSnapshot = await core.invoke('viewport_benchmark_snapshot');
      if (Number(Reflect.get(lastSnapshot ?? {}, 'instanceCount')) === target) return lastSnapshot;
      // oxlint-disable-next-line eslint/no-await-in-loop -- A frame-sized backoff observes the renderer without busy-polling.
      await new Promise<void>((resolve) => window.setTimeout(resolve, 16));
    }
    throw new Error(`Timed out waiting for ${target} native instances: ${JSON.stringify(lastSnapshot)}`);
  }, expected);
}

async function waitForFocusIdleBenchmark(minSampleCount: number): Promise<unknown> {
  return browser.tauri.execute(async ({ core }, minimum) => {
    await core.invoke('viewport_e2e_reset_benchmark');
    const deadline = Date.now() + 5_000;
    let lastSnapshot: unknown = null;
    while (Date.now() < deadline) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Idle Focus percentiles must be sampled after the bounded window is cleared.
      lastSnapshot = await core.invoke('viewport_benchmark_snapshot');
      if (
        Number(Reflect.get(lastSnapshot ?? {}, 'instanceCount')) === 1 &&
        Number(Reflect.get(lastSnapshot ?? {}, 'frameSampleCount')) >= minimum
      ) {
        return lastSnapshot;
      }
      // oxlint-disable-next-line eslint/no-await-in-loop -- A frame-sized backoff observes the renderer without busy-polling.
      await new Promise<void>((resolve) => window.setTimeout(resolve, 16));
    }
    throw new Error(`Focus idle frame sample did not refill: ${JSON.stringify(lastSnapshot)}`);
  }, minSampleCount);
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

function browseLocationKeys(page: unknown): string[] {
  const assets = Reflect.get(page ?? {}, 'assets');
  if (!Array.isArray(assets)) return [];
  return assets.map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')));
}

function canvasDisplayedEdgeGap(left: ReadonlyArray<number>, right: ReadonlyArray<number>): number {
  const leftMaxX = left[0]! + left[2]!;
  const leftMaxY = left[1]! + left[3]!;
  const rightMaxX = right[0]! + right[2]!;
  const rightMaxY = right[1]! + right[3]!;
  const dx = leftMaxX < right[0]! ? right[0]! - leftMaxX : rightMaxX < left[0]! ? left[0]! - rightMaxX : 0;
  const dy = leftMaxY < right[1]! ? right[1]! - leftMaxY : rightMaxY < left[1]! ? left[1]! - rightMaxY : 0;
  return dx === 0 ? dy : dy === 0 ? dx : Math.hypot(dx, dy);
}

function canvasRectFromUnknown(value: unknown): number[] | null {
  if (!Array.isArray(value) || value.length !== 4) return null;
  const rect = value.map(Number);
  return rect.every(Number.isFinite) ? rect : null;
}

function canvasRectsClose(left: ReadonlyArray<number>, right: ReadonlyArray<number>, epsilon = 0.6): boolean {
  return (
    left.length === 4 &&
    right.length === 4 &&
    left.every((value, index) => Math.abs(value - (right[index] ?? 0)) < epsilon)
  );
}

async function readLibraryCanvasRects(): Promise<Record<string, number[] | null>> {
  const rects = await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const readRects = Reflect.get(bridge ?? {}, 'getLibraryCanvasRects');
    if (typeof readRects !== 'function') throw new TypeError('Missing getLibraryCanvasRects bridge');
    return Reflect.apply(readRects, bridge, []);
  });
  if (typeof rects !== 'object' || rects === null) return {};
  return Object.fromEntries(
    Object.entries(rects).map(([locationKey, value]) => [locationKey, canvasRectFromUnknown(value)]),
  );
}

function canvasRectsOverlap(left: ReadonlyArray<number>, right: ReadonlyArray<number>): boolean {
  if (left.length !== 4 || right.length !== 4) return false;
  const overlapX = Math.min(left[0]! + left[2]!, right[0]! + right[2]!) - Math.max(left[0]!, right[0]!);
  const overlapY = Math.min(left[1]! + left[3]!, right[1]! + right[3]!) - Math.max(left[1]!, right[1]!);
  return overlapX > 0.05 && overlapY > 0.05;
}

async function revealAndPickNativeCanvasItem(itemId: string): Promise<void> {
  const probe = await browser.tauri.execute(async ({ core }, expected) => {
    const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
    if (!viewport) throw new TypeError('Canvas viewport is unavailable');
    const viewportWidth = viewport.clientWidth;
    const viewportHeight = viewport.clientHeight;
    await core.invoke('viewport_reveal_item', { payload: { itemId: expected } });
    const benchmark = await core.invoke('viewport_benchmark_snapshot');
    const hits = new Set<string>();
    for (let y = 8; y < viewportHeight - 8; y += 24) {
      for (let x = 8; x < viewportWidth - 8; x += 24) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded native picks locate a revealed Canvas item.
        const picked = await core.invoke('viewport_pick', { payload: { x, y } });
        const pickedId = Reflect.get(picked ?? {}, 'itemId');
        if (typeof pickedId === 'string' && pickedId.length > 0) hits.add(pickedId);
      }
    }
    return {
      expected,
      found: hits.has(expected) ? expected : ([...hits][0] ?? null),
      hits: [...hits],
      instanceCount: Number(Reflect.get(benchmark ?? {}, 'instanceCount')),
      viewportWidth,
      viewportHeight,
    };
  }, itemId);
  if (probe.found !== itemId) {
    throw new TypeError(`Canvas restore pick missed ${itemId}: ${JSON.stringify(probe)}`);
  }
}

async function scanNativeCanvasHits(): Promise<string[]> {
  return browser.tauri.execute(async ({ core }) => {
    const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
    if (!viewport) throw new TypeError('Canvas viewport is unavailable');
    const hits = new Set<string>();
    for (let y = 8; y < viewport.clientHeight - 8; y += 24) {
      for (let x = 8; x < viewport.clientWidth - 8; x += 24) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded native picks observe the current Canvas camera.
        const picked = await core.invoke('viewport_pick', { payload: { x, y } });
        const pickedId = Reflect.get(picked ?? {}, 'itemId');
        if (typeof pickedId === 'string' && pickedId.length > 0) hits.add(pickedId);
      }
    }
    return [...hits];
  });
}

async function applyCanvasNativeCommit(commit: unknown): Promise<void> {
  await browser.execute((payload) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const applyCommit = Reflect.get(bridge ?? {}, 'applyCanvasNativeCommit');
    if (typeof applyCommit !== 'function') throw new TypeError('Missing applyCanvasNativeCommit bridge');
    const positions = Reflect.get(payload ?? {}, 'positions');
    const normalized = {
      anchorItemId:
        Reflect.get(payload ?? {}, 'anchorItemId') ?? Reflect.get(payload ?? {}, 'anchor_item_id'),
      positions: Array.isArray(positions)
        ? positions.map((position) => ({
            itemId: Reflect.get(position ?? {}, 'itemId') ?? Reflect.get(position ?? {}, 'item_id'),
            rect: Reflect.get(position ?? {}, 'rect'),
            previousRect:
              Reflect.get(position ?? {}, 'previousRect') ??
              Reflect.get(position ?? {}, 'previous_rect') ??
              null,
          }))
        : [],
    };
    Reflect.apply(applyCommit, bridge, [normalized]);
  }, commit);
}

async function applyCanvasHistory(kind: 'undo' | 'redo'): Promise<void> {
  await browser.execute((redo: boolean) => {
    const active = document.activeElement;
    if (active instanceof HTMLElement) active.blur();
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const applyHistory = Reflect.get(bridge ?? {}, redo ? 'redoCanvas' : 'undoCanvas');
    if (typeof applyHistory !== 'function') {
      throw new TypeError(redo ? 'Missing redoCanvas bridge' : 'Missing undoCanvas bridge');
    }
    Reflect.apply(applyHistory, bridge, []);
  }, kind === 'redo');
}

async function dispatchViewportKey(
  key: 'ArrowRight' | 'ArrowLeft' | 'ArrowUp' | 'ArrowDown' | 'PageDown' | 'PageUp' | 'Home' | 'End',
  count = 1,
  shift = false,
): Promise<void> {
  await browser.execute(
    (payload) => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
      listbox.focus();
      for (let index = 0; index < payload.count; index += 1) {
        listbox.dispatchEvent(
          new KeyboardEvent('keydown', {
            key: payload.key,
            code: payload.key,
            bubbles: true,
            cancelable: true,
            shiftKey: payload.shift,
            repeat: index > 0,
          }),
        );
      }
    },
    { count, key, shift },
  );
}

async function dispatchViewportHeldArrow(key: 'ArrowRight' | 'ArrowLeft', count: number): Promise<void> {
  await dispatchViewportKey(key, count);
}

async function dispatchViewportSelectAll(): Promise<void> {
  await browser.execute(() => {
    const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
    listbox.focus();
    const mac = /Mac/.test(navigator.platform);
    listbox.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'a',
        code: 'KeyA',
        bubbles: true,
        cancelable: true,
        metaKey: mac,
        ctrlKey: !mac,
      }),
    );
  });
}

async function readSmokeLibrarySelection(): Promise<{
  selectedLocationKey: string | null;
  selectedLocationKeys: string[];
}> {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const getSelection = Reflect.get(bridge ?? {}, 'getSelection');
    if (typeof getSelection !== 'function') throw new TypeError('Missing selection bridge');
    const value = Reflect.apply(getSelection, bridge, []);
    const selectedLocationKey = Reflect.get(value ?? {}, 'selectedLocationKey');
    const selectedLocationKeys = Reflect.get(value ?? {}, 'selectedLocationKeys');
    return {
      selectedLocationKey: typeof selectedLocationKey === 'string' ? selectedLocationKey : null,
      selectedLocationKeys: Array.isArray(selectedLocationKeys)
        ? selectedLocationKeys.filter((key) => typeof key === 'string')
        : [],
    };
  });
}

async function waitForNativeGridIdentityCount(total: number): Promise<string> {
  let lastKey = '';
  await browser.waitUntil(
    async () => {
      const snapshot = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_grid_snapshot'));
      const items = Reflect.get(snapshot ?? {}, 'items');
      if (!Array.isArray(items) || Number(Reflect.get(snapshot ?? {}, 'total')) !== total) return false;
      const key = Reflect.get(items.at(-1) ?? {}, 'locationKey');
      if (typeof key !== 'string' || key.length === 0) return false;
      lastKey = key;
      return items.length === total;
    },
    { timeout: 10_000, timeoutMsg: `Native Grid catalog did not expose ${String(total)} identities` },
  );
  return lastKey;
}

function inspectorSequence(name: string): number {
  const match = /^image-(\d+)\.png$/u.exec(name);
  if (!match) throw new TypeError(`Inspector name is not a smoke corpus file: ${name}`);
  return Number(match[1]);
}

async function enableBalancedChrome(): Promise<void> {
  await $('[data-testid="preferences-trigger"]').click();
  await $('[data-testid="preferences-tab-interface"]').click();
  await $('[data-testid="preferences-preset-balanced"]').click();
  await $('[data-testid="preferences-done"]').click();
  await $('[data-testid="zoom-in"]').waitForDisplayed({ timeout: 5_000 });
}

/** Same UTF-16 code-unit order as the default `toSorted` used by the idle-command assertion. */
function compareCommandTestIds(left: string | null, right: string | null): number {
  const leftText = String(left);
  const rightText = String(right);
  if (leftText < rightText) return -1;
  if (leftText > rightText) return 1;
  return 0;
}

async function returnToIdleHome(): Promise<void> {
  await browser.refresh();
  await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
  await expect($('[data-testid="library-total"]')).toHaveText('0');
}

interface NativeGridDensityProbe {
  readonly targetHeight: number;
  readonly viewportWidth: number;
  readonly rowItemCount: number;
  readonly anchorVisible: boolean;
}

async function readNativeGridDensityProbe(anchorLocationKey: string): Promise<NativeGridDensityProbe> {
  return browser.tauri.execute(async ({ core }, expectedAnchor) => {
    const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
    if (!viewport) throw new TypeError('Grid viewport is unavailable');
    const viewportWidth = viewport.clientWidth;
    const viewportHeight = viewport.clientHeight;
    let scanY: number | null = null;
    for (let y = 12; y < viewportHeight - 12 && scanY === null; y += 28) {
      for (let x = 16; x < viewportWidth - 16; x += 48) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded native picks locate the visible anchor row.
        const picked = await core.invoke('viewport_pick', { payload: { x, y } });
        if (Reflect.get(picked ?? {}, 'itemId') === expectedAnchor) {
          scanY = y;
          break;
        }
      }
    }
    if (scanY === null) {
      throw new TypeError(`Native Grid pick never hit the active anchor ${expectedAnchor}`);
    }
    const ids = new Set<string>();
    for (let x = 12; x < viewportWidth - 12; x += 12) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- One scanline counts justified items on the anchor row.
      const picked = await core.invoke('viewport_pick', { payload: { x, y: scanY } });
      const itemId = Reflect.get(picked ?? {}, 'itemId');
      if (typeof itemId === 'string' && itemId.length > 0) ids.add(itemId);
    }
    const grid = await core.invoke('viewport_grid_snapshot');
    const visibility = await core.invoke('viewport_visibility_snapshot');
    const visibleItemIds = Reflect.get(visibility ?? {}, 'visibleItemIds');
    return {
      targetHeight: Number(Reflect.get(grid ?? {}, 'targetHeight')),
      viewportWidth,
      rowItemCount: ids.size,
      anchorVisible: Array.isArray(visibleItemIds) && visibleItemIds.includes(expectedAnchor),
    };
  }, anchorLocationKey);
}

async function openNativeRenameFromSelection(locationKeys: ReadonlyArray<string>): Promise<void> {
  await browser.execute((keys) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
    if (typeof selectLocationSet !== 'function') throw new TypeError('Missing selectLocationSet bridge');
    Reflect.apply(selectLocationSet, bridge, [keys]);
  }, locationKeys);
  await $('[data-testid="command-palette-trigger"]').click();
  await expect($('[data-testid="command-palette"]')).toBeDisplayed();
  // Rename stays out of the idle four, with or without a library. The query is the product path.
  await $('[data-testid="command-palette-input"]').setValue('Renommer');
  const renameCommand = $('[data-testid="command-rename-selection"]');
  await renameCommand.waitForDisplayed({ timeout: 5_000 });
  await expect(renameCommand).not.toHaveAttribute('aria-disabled', 'true');
  await renameCommand.click();
  await expect($('[data-testid="rename-panel"]')).toBeDisplayed();
}

async function waitForMediaWorkerReady(): Promise<unknown> {
  return browser.tauri.execute(async ({ core }) => {
    const deadline = Date.now() + 10_000;
    let lastStatus: unknown = null;
    while (Date.now() < deadline) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Process readiness is asynchronous and bounded by the startup contract.
      lastStatus = await core.invoke('media_worker_status');
      if (
        typeof lastStatus === 'object' &&
        lastStatus !== null &&
        Reflect.get(lastStatus, 'available') === true &&
        ['ready', 'busy'].includes(String(Reflect.get(lastStatus, 'health')))
      ) {
        return lastStatus;
      }
      // oxlint-disable-next-line eslint/no-await-in-loop -- A short backoff observes the worker handshake without busy-polling.
      await new Promise<void>((resolve) => window.setTimeout(resolve, 25));
    }
    throw new Error(`Timed out waiting for the media worker: ${JSON.stringify(lastStatus)}`);
  });
}

describe('Infinite Viewer native desktop smoke', () => {
  it('boots the Tauri shell and exposes the native viewport boundary', async () => {
    const app = $('[data-testid="atlas-app"]');
    await app.waitForDisplayed({ timeout: 15_000 });
    const webviewReadyMs = Number(await app.getAttribute('data-webview-ready-ms'));
    expect(Number.isFinite(webviewReadyMs)).toBe(true);
    expect(webviewReadyMs).toBeLessThan(15_000);
    await expect($('[data-testid="atlas-toolbar"]')).toBeDisplayed();
    await expect($('[data-testid="atlas-viewport"]')).toBeDisplayed();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-balanced"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-status"]')).toBeDisplayed();
    const renderer = $('[data-testid="renderer-backend"]');
    await renderer.waitUntil(async () => (await renderer.getText()) !== 'initializing', {
      timeout: 15_000,
      timeoutMsg: 'native wgpu renderer did not leave the initializing state',
    });
    await expect($('[data-testid="media-worker-health"]')).toBeDisplayed();
    const workerStatus = await waitForMediaWorkerReady();
    expect(isWorkerStatus(workerStatus)).toBe(true);
    if (!isWorkerStatus(workerStatus)) throw new TypeError('Unexpected media worker status payload');
    expect(workerStatus.available).toBe(true);
    expect(['ready', 'busy']).toContain(workerStatus.health);
    expect(workerStatus.workerGeneration).toBeGreaterThanOrEqual(0);
    const benchmark = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_benchmark_snapshot'),
    );
    expect(isBenchmarkSnapshot(benchmark)).toBe(true);
    if (!isBenchmarkSnapshot(benchmark)) throw new TypeError('Unexpected viewport benchmark payload');
    expect(Number.isSafeInteger(benchmark.frameSampleCount)).toBe(true);
    expect(benchmark.frameSampleCount).toBeGreaterThanOrEqual(0);
    expect(benchmark.frameCpuP50Ms).toBeLessThanOrEqual(benchmark.frameCpuP95Ms);
    expect(benchmark.frameCpuP95Ms).toBeLessThanOrEqual(benchmark.frameCpuP99Ms);
    expect(benchmark.frameCpuP99Ms).toBeLessThanOrEqual(benchmark.frameCpuMaxMs);
  });

  it('opens the display menu and restores focus without changing the native viewport mode', async () => {
    const app = $('[data-testid="atlas-app"]');
    const layout = await app.getAttribute('data-layout-mode');
    const initialTheme = await app.getAttribute('data-theme');
    if (initialTheme !== 'light' && initialTheme !== 'dark') throw new TypeError('Missing native theme');
    await chooseViewerOption('theme-toggle');
    await expect(app).not.toHaveAttribute('data-theme', initialTheme);
    await $('[data-testid="viewer-options-trigger"]').click();
    await expect($('[data-testid="viewer-options-menu"]')).toBeDisplayed();
    await browser.execute(() => {
      document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await expect($('[data-testid="viewer-options-menu"]')).not.toBeDisplayed();
    await expect($('[data-testid="viewer-options-trigger"]')).toBeFocused();
    await expect(app).toHaveAttribute('data-layout-mode', layout ?? 'grid');
    await chooseViewerOption('theme-toggle');
    await expect(app).toHaveAttribute('data-theme', initialTheme ?? 'dark');
  });

  it('keeps image-only customization recoverable inside the native WebView', async () => {
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="preferences-trigger"]').click();
    await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();
    await $('[data-testid="theme-style-shadcn"]').click();
    await expect(app).toHaveAttribute('data-theme-style', 'shadcn');
    await $('[data-testid="font-family-humanist"]').click();
    await browser.execute((nextValue) => {
      const control = document.querySelector<HTMLInputElement>('[data-testid="font-scale"]');
      const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
      const setter = Reflect.get(descriptor ?? {}, 'set');
      if (!control || typeof setter !== 'function') throw new TypeError('Missing native font scale setter');
      Reflect.apply(setter, control, [nextValue]);
      control.dispatchEvent(new Event('input', { bubbles: true }));
    }, '1.2');
    await expect(app).toHaveAttribute('data-font-family', 'humanist');
    await expect(app).toHaveAttribute('data-font-scale', '1.2');
    await $('[data-testid="preferences-tab-interface"]').click();
    await $('[data-testid="preferences-preset-minimal"]').click();
    await expect(app).toHaveAttribute('data-toolbar-visible', 'true');
    await expect(app).toHaveAttribute('data-status-visible', 'false');
    await expect($('[data-testid="atlas-sidebar"]')).toBeDisplayed();
    await $('[data-testid="preferences-preset-image-only"]').click();
    await expect(app).toHaveAttribute('data-toolbar-visible', 'false');
    await expect(app).toHaveAttribute('data-status-visible', 'false');
    await $('[data-testid="preferences-done"]').click();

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
    await $('[data-testid="preferences-tab-appearance"]').click();
    await expect(app).toHaveAttribute('data-font-family', 'humanist');
    await expect(app).toHaveAttribute('data-font-scale', '1.2');
    await $('[data-testid="theme-style-macos"]').click();
    await $('[data-testid="theme-dark"]').click();
    await $('[data-testid="font-family-geist"]').click();
    await browser.execute((nextValue) => {
      const control = document.querySelector<HTMLInputElement>('[data-testid="font-scale"]');
      const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
      const setter = Reflect.get(descriptor ?? {}, 'set');
      if (!control || typeof setter !== 'function') throw new TypeError('Missing native font scale setter');
      Reflect.apply(setter, control, [nextValue]);
      control.dispatchEvent(new Event('input', { bubbles: true }));
    }, '1');
    await $('[data-testid="preferences-done"]').click();
  });

  it('keeps the home idle after a cold WebView reload and reopens the last folder on click', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-reopen-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
      const rootId = await browser.tauri.execute(async ({ core }, path) => {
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
        const scannedRootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof scannedRootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        await core.invoke('library_choose_catalog_sources', { sourceIds: [scannedRootId] });
        return scannedRootId;
      }, scanRoot);

      await browser.refresh();
      await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
      await expect($('[data-testid="library-total"]')).toHaveText('0');
      const reopenedSource = $(`[data-testid="library-source-${rootId}"]`);
      await expect(reopenedSource).toBeDisplayed();
      await expect(reopenedSource).not.toHaveAttribute('aria-current');
      await reopenedSource.click();
      await expect(reopenedSource).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');
      const restored = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_open_last_library', { limit: 1 }),
      );
      expect(Reflect.get(restored ?? {}, 'rootId')).toBe(rootId);
      expect(String(Reflect.get(restored ?? {}, 'rootPath'))).toMatch(/^infinite-viewer-e2e-reopen-/);
      const benchmark = await waitForNativeInstanceCount(1);
      expect(Number(Reflect.get(benchmark ?? {}, 'instanceCount'))).toBe(1);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('switches recent libraries through the native catalogue and watcher boundary', async () => {
    const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-library-switch-'));
    const firstRoot = join(fixtureRoot, 'premiere');
    const secondRoot = join(fixtureRoot, 'seconde');
    try {
      await Promise.all([mkdir(firstRoot), mkdir(secondRoot)]);
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(firstRoot, 'premiere.png'), png),
        writeFile(join(secondRoot, 'seconde.png'), png),
      ]);
      const roots = await browser.tauri.execute(
        async ({ core }, paths) => {
          const scan = async (path: string) => {
            const internals = Reflect.get(window, '__TAURI_INTERNALS__');
            const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
            if (typeof transformCallback !== 'function') {
              throw new TypeError('Tauri callback API is unavailable');
            }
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
            return rootId;
          };
          const scannedRoots = {
            first: await scan(paths.first),
            second: await scan(paths.second),
          };
          await core.invoke('library_choose_catalog_sources', {
            sourceIds: [scannedRoots.first, scannedRoots.second],
          });
          return scannedRoots;
        },
        { first: firstRoot, second: secondRoot },
      );

      await browser.refresh();
      await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
      const firstSource = $(`[data-testid="library-source-${roots.first}"]`);
      const secondSource = $(`[data-testid="library-source-${roots.second}"]`);
      await expect(secondSource).toBeDisplayed();
      await expect(secondSource).not.toHaveAttribute('aria-current');
      await expect(firstSource).toBeDisplayed();
      await expect(firstSource).not.toHaveAttribute('aria-current');
      await secondSource.click();
      await expect(secondSource).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="inspector-name"]')).toHaveText('seconde.png');
      await firstSource.click();
      await expect(firstSource).toHaveAttribute('aria-current', 'page');
      await expect(secondSource).not.toHaveAttribute('aria-current');
      await expect($('[data-testid="inspector-name"]')).toHaveText('premiere.png');

      const recent = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_list_recent_libraries', { limit: 2 }),
      );
      expect(Array.isArray(recent)).toBe(true);
      if (!Array.isArray(recent)) throw new TypeError('Recent library payload is malformed');
      expect(recent.map((library) => Reflect.get(library ?? {}, 'rootId'))).toEqual([
        roots.second,
        roots.first,
      ]);

      await rm(secondRoot, { recursive: true, force: true });
      const fallback = await browser.tauri.execute(async ({ core }) => {
        const restored = await core.invoke('library_open_last_library', { limit: 1 });
        const available = await core.invoke('library_list_recent_libraries', { limit: 2 });
        return { restored, available };
      });
      expect(Reflect.get(fallback.restored ?? {}, 'rootId')).toBe(roots.first);
      const availableRootIds = Array.isArray(fallback.available)
        ? fallback.available.map((library) => Reflect.get(library ?? {}, 'rootId'))
        : [];
      expect(availableRootIds[0]).toBe(roots.first);
      expect(availableRootIds).not.toContain(roots.second);
    } finally {
      await rm(fixtureRoot, { recursive: true, force: true });
    }
  });

  it('keeps high-frequency UI actions responsive', async () => {
    // The previous test leaves a library current. Idle suggestions are the home four.
    await returnToIdleHome();
    const app = $('[data-testid="atlas-app"]');
    await $('[data-testid="layout-canvas"]').click();
    await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
    await chooseViewerOption('theme-toggle');
    await $('[data-testid="command-palette-trigger"]').click();
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    const restingCommands = await browser.execute(() => {
      const rows = document.querySelectorAll<HTMLElement>(
        '[data-testid="command-palette"] [data-testid^="command-"]:not([data-testid="command-palette-input"])',
      );
      return [...rows].map((row) => {
        const style = getComputedStyle(row);
        return {
          id: row.getAttribute('data-testid'),
          highlighted: row.hasAttribute('data-highlighted'),
          backgroundColor: style.backgroundColor,
          borderWidth: style.borderWidth,
        };
      });
    });
    expect(
      restingCommands.map((row) => row.id).toSorted((left, right) => compareCommandTestIds(left, right)),
    ).toEqual(['command-open-folder', 'command-open-image', 'command-open-samples', 'command-theme']);
    expect(restingCommands.every((row) => row.borderWidth === '0px')).toBe(true);
    expect(
      restingCommands
        .filter((row) => !row.highlighted)
        .every((row) => row.backgroundColor === 'rgba(0, 0, 0, 0)' || row.backgroundColor === 'transparent'),
    ).toBe(true);
    await browser.keys('Escape');
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
  });

  it('keeps native library search root-scoped and paginated', async () => {
    const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-search-'));
    const primaryRoot = join(fixtureRoot, 'primary');
    const secondaryRoot = join(fixtureRoot, 'secondary');
    try {
      await Promise.all([mkdir(primaryRoot), mkdir(secondaryRoot)]);
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(primaryRoot, 'bretagne-alpha.png'), png),
        writeFile(join(primaryRoot, 'bretagne-beta.png'), png),
        writeFile(join(primaryRoot, 'normandie.png'), png),
        writeFile(join(secondaryRoot, 'bretagne-foreign.png'), png),
      ]);

      const result = await browser.tauri.execute(
        async ({ core }, roots) => {
          const scan = async (path: string) => {
            const internals = Reflect.get(window, '__TAURI_INTERNALS__');
            const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
            if (typeof transformCallback !== 'function') {
              throw new TypeError('Tauri callback API is unavailable');
            }
            const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
            if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
            const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
            const response = await core.invoke('library_scan_folder', {
              folderGrantId,
              scanId: crypto.randomUUID(),
              onProgress: `__CHANNEL__:${callbackId}`,
            });
            const rootId = Reflect.get(response ?? {}, 'rootId');
            if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
            return rootId;
          };

          const primaryRootId = await scan(roots.primary);
          const secondaryRootId = await scan(roots.secondary);
          const search = (rootId: string, offset: number, limit: number) =>
            core.invoke('library_search_assets', { rootId, query: 'bretagne', offset, limit });
          return {
            primaryRootId,
            secondaryRootId,
            primaryFirst: await search(primaryRootId, 0, 1),
            primarySecond: await search(primaryRootId, 1, 1),
            primaryBeyond: await search(primaryRootId, 20, 10),
            secondary: await search(secondaryRootId, 0, 20),
          };
        },
        { primary: primaryRoot, secondary: secondaryRoot },
      );

      expect(result.primaryRootId).not.toBe(result.secondaryRootId);
      for (const page of [
        result.primaryFirst,
        result.primarySecond,
        result.primaryBeyond,
        result.secondary,
      ]) {
        expect(isSearchPage(page)).toBe(true);
      }
      if (
        !isSearchPage(result.primaryFirst) ||
        !isSearchPage(result.primarySecond) ||
        !isSearchPage(result.primaryBeyond) ||
        !isSearchPage(result.secondary)
      ) {
        throw new TypeError('Unexpected library search payload');
      }
      expect(result.primaryFirst).toMatchObject({
        rootId: result.primaryRootId,
        query: 'bretagne',
        offset: 0,
        total: 2,
      });
      expect(result.primarySecond).toMatchObject({
        rootId: result.primaryRootId,
        query: 'bretagne',
        offset: 1,
        total: 2,
      });
      expect(result.primaryFirst.assets).toHaveLength(1);
      expect(result.primarySecond.assets).toHaveLength(1);
      expect(result.primaryBeyond.assets).toEqual([]);
      const primaryNames = [...result.primaryFirst.assets, ...result.primarySecond.assets].map((asset) =>
        Reflect.get(asset ?? {}, 'fileName'),
      );
      expect(primaryNames).toEqual(['bretagne-alpha.png', 'bretagne-beta.png']);
      expect(result.secondary).toMatchObject({
        rootId: result.secondaryRootId,
        query: 'bretagne',
        offset: 0,
        total: 1,
      });
      expect(result.secondary.assets).toHaveLength(1);
      expect(Reflect.get(result.secondary.assets[0] ?? {}, 'fileName')).toBe('bretagne-foreign.png');
    } finally {
      await rm(fixtureRoot, { recursive: true, force: true });
    }
  });

  it('persists focused classification shortcuts and inspector geometry through the native catalogue', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-classification-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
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
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Browse did not return the classification fixture');
        }
        const offset = Reflect.get(page ?? {}, 'offset');
        const total = Reflect.get(page ?? {}, 'total');
        if (!Number.isInteger(offset) || offset < 0 || !Number.isInteger(total) || total < 0) {
          throw new TypeError('Classification browse page has invalid pagination metadata');
        }
        return { assets, rootId, offset, total };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          Reflect.apply(hydrateLibrary, bridge, [payload]);
        },
        { ...scan, rootPath: scanRoot },
      );

      const locationKey = Reflect.get(scan.assets[0] ?? {}, 'locationKey');
      if (typeof locationKey !== 'string') throw new TypeError('Classification fixture has no location key');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(locationKey);

      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');
      await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
      await browser.execute(() => {
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
        surface.focus();
      });
      await browser.keys('5');
      await expect($('[data-testid="inspector-rating-5"]')).toHaveAttribute('aria-pressed', 'true');
      await browser.keys('f');
      await expect($('[data-testid="inspector-favorite"]')).toHaveAttribute('aria-pressed', 'true');
      await browser.keys('6');
      await expect($('[data-testid="inspector-label-red"]')).toHaveAttribute('aria-pressed', 'true');
      await $('[data-testid="geometry-rotate-right"]').click();
      await expect($('[data-testid="inspector-rotation-value"]')).toHaveText('90°');
      await $('[data-testid="geometry-crop-free"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).toBeDisplayed();
      await $('[data-testid="geometry-crop-apply"]').click();
      await expect($('[data-testid="geometry-crop-apply"]')).not.toExist();

      const persisted = await browser.tauri.execute(async ({ core }, rootId) => {
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Persisted classification fixture is unavailable');
        }
        return assets[0];
      }, scan.rootId);
      expect(persisted).toMatchObject({
        rating: 5,
        favorite: true,
        label: 'red',
        quarterTurns: 1,
        straightenDegrees: 0,
        geometryRevision: 2,
        crop: { x: 0, y: 0, width: 1, height: 1 },
      });
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('filters combined classifications through the native catalogue and sidebar', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-filters-'));
    try {
      const samples = ['01-horizon.png', '02-portrait.png', '03-grid.png'] as const;
      await Promise.all(
        samples.map(async (name) => {
          const source = new URL(
            `../../../../apps/desktop/src-tauri/resources/sample-library/${name}`,
            import.meta.url,
          );
          await writeFile(join(scanRoot, name), await readFile(source));
        }),
      );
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
        const initialPage = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 3 });
        const initialAssets = Reflect.get(initialPage ?? {}, 'assets');
        if (!Array.isArray(initialAssets) || initialAssets.length !== 3) {
          throw new TypeError('Browse did not return the filter fixtures');
        }
        const classificationByName = new Map([
          ['01-horizon.png', { rating: 5, favorite: true, label: 'red' }],
          ['02-portrait.png', { rating: 4, favorite: true, label: 'yellow' }],
          ['03-grid.png', { rating: 5, favorite: false, label: 'red' }],
        ]);
        const assets = initialAssets.map((asset) => {
          const fileName = Reflect.get(asset ?? {}, 'fileName');
          const assetId = Reflect.get(asset ?? {}, 'assetId');
          const classification = classificationByName.get(String(fileName));
          if (typeof assetId !== 'string' || !classification) {
            throw new TypeError('Filter fixture identity is invalid');
          }
          return { assetId, ...classification };
        });
        await core.invoke('library_update_classifications', { payload: { assets } });
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 3 });
        return { page, rootId };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const assets = Reflect.get(payload.page ?? {}, 'assets');
          const total = Reflect.get(payload.page ?? {}, 'total');
          const offset = Reflect.get(payload.page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            { rootId: payload.rootId, rootPath: payload.rootPath, total, offset, assets },
          ]);
        },
        { ...scan, rootPath: scanRoot },
      );

      await expandBrowseFilters();
      await expect($('[data-testid="filter-result"]')).toHaveText('3/3');
      await $('[data-testid="filter-rating-4"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('3');
      await $('[data-testid="filter-favorite"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      await $('[data-testid="filter-label-red"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await expect($('[data-testid="filter-result"]')).toHaveText('1/3');
      await expect($('[data-testid="inspector-name"]')).toHaveText('01-horizon.png');

      const filtered = await browser.tauri.execute(async ({ core }, rootId) => {
        return core.invoke('library_browse_filtered_page', {
          rootId,
          filter: { minimumRating: 4, favoriteOnly: true, label: 'red' },
          offset: 0,
          limit: 3,
        });
      }, scan.rootId);
      expect(Reflect.get(filtered ?? {}, 'total')).toBe(1);
      const filteredAssets = Reflect.get(filtered ?? {}, 'assets');
      expect(filteredAssets).toHaveLength(1);
      expect(Reflect.get(filteredAssets?.[0] ?? {}, 'layoutIndex')).toBe(0);

      await $('[data-testid="filter-clear"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText('3');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('persists manual collections and root-scoped membership through native IPC', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-collections-'));
    try {
      const sampleRoot = join(process.cwd(), '../../apps/desktop/src-tauri/resources/sample-library');
      await Promise.all(
        ['01-horizon.png', '02-portrait.png', '03-grid.png'].map(async (name) =>
          writeFile(join(scanRoot, name), await readFile(join(sampleRoot, name))),
        ),
      );
      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scan = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId: crypto.randomUUID(),
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(scan ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 3 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 3)
          throw new TypeError('Collection fixture is incomplete');
        const locationKeys = assets.map((asset) => Reflect.get(asset ?? {}, 'locationKey'));
        if (locationKeys.some((value) => typeof value !== 'string')) {
          throw new TypeError('Collection fixture lacks opaque locations');
        }
        const created = await core.invoke('library_create_collection', { name: 'Portfolio natif' });
        const collectionId = Reflect.get(created ?? {}, 'collectionId');
        if (typeof collectionId !== 'string') throw new TypeError('Collection creation lacked an identity');
        const added = await core.invoke('library_add_to_collection', {
          rootId,
          collectionId,
          locationKeys: locationKeys.slice(0, 2),
        });
        const listedAfterAdd = await core.invoke('library_list_collections', { rootId });
        const collectionPage = await core.invoke('library_browse_collection_page', {
          rootId,
          collectionId,
          filter: { minimumRating: null, favoriteOnly: false, label: null },
          offset: 0,
          limit: 10,
        });
        const removed = await core.invoke('library_remove_from_collection', {
          rootId,
          collectionId,
          locationKeys: locationKeys.slice(1, 2),
        });
        const listedAfterRemove = await core.invoke('library_list_collections', { rootId });
        const deleted = await core.invoke('library_delete_collection', { collectionId });
        const listedAfterDelete = await core.invoke('library_list_collections', { rootId });
        return {
          added,
          collectionId,
          collectionPage,
          deleted,
          listedAfterAdd,
          listedAfterDelete,
          listedAfterRemove,
          removed,
        };
      }, scanRoot);

      expect(Reflect.get(outcome.added ?? {}, 'collectionId')).toBe(outcome.collectionId);
      expect(Reflect.get(outcome.added ?? {}, 'changedCount')).toBe(2);
      expect(Reflect.get(outcome.collectionPage ?? {}, 'total')).toBe(2);
      expect(Reflect.get(outcome.removed ?? {}, 'changedCount')).toBe(1);
      expect(
        Array.isArray(outcome.listedAfterAdd) && Reflect.get(outcome.listedAfterAdd[0] ?? {}, 'assetCount'),
      ).toBe(2);
      expect(
        Array.isArray(outcome.listedAfterRemove) &&
          Reflect.get(outcome.listedAfterRemove[0] ?? {}, 'assetCount'),
      ).toBe(1);
      expect(outcome.deleted).toBe(true);
      expect(outcome.listedAfterDelete).toEqual([]);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('streams bounded scan progress through the native channel', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-scan-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all(
        Array.from({ length: 257 }, (_, index) =>
          writeFile(join(scanRoot, `fixture-${index.toString().padStart(3, '0')}.png`), png),
        ),
      );
      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const messages: Array<unknown> = [];
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(
          Reflect.apply(transformCallback, internals, [
            (rawMessage: unknown) => {
              if (typeof rawMessage !== 'object' || rawMessage === null || !('message' in rawMessage)) return;
              messages.push(Reflect.get(rawMessage, 'message'));
            },
          ]),
        );
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        const page =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        return { messages, page, result, scanId };
      }, scanRoot);

      expect(outcome.messages.length).toBeGreaterThanOrEqual(2);
      expect(outcome.messages.every(isScanProgress)).toBe(true);
      const progress = outcome.messages.filter(isScanProgress);
      expect(progress.every(({ scanId }) => scanId === outcome.scanId)).toBe(true);
      expect(progress.every(({ recoveredFromScanId }) => recoveredFromScanId === null)).toBe(true);
      expect(progress.every(({ processedCount, totalCount }) => processedCount <= totalCount)).toBe(true);
      expect(
        progress.every(
          (snapshot, index) =>
            index === 0 ||
            (snapshot.processedCount >= (progress[index - 1]?.processedCount ?? 0) &&
              snapshot.committedCount >= (progress[index - 1]?.committedCount ?? 0)),
        ),
      ).toBe(true);
      expect(progress.some(({ processedCount, completed }) => processedCount > 0 && !completed)).toBe(true);
      expect(progress.at(-1)?.completed).toBe(true);
      expect(progress.at(-1)?.committedCount).toBe(257);
      expect(Reflect.get(outcome.result ?? {}, 'discoveredCount')).toBe(257);
      expect(Reflect.get(outcome.result ?? {}, 'scanId')).toBe(outcome.scanId);
      expect(Reflect.get(outcome.page ?? {}, 'total')).toBe(257);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('cancels an active native scan and retries without stale lease state', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-cancel-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all(
        Array.from({ length: 257 }, (_, index) =>
          writeFile(join(scanRoot, `fixture-${index.toString().padStart(3, '0')}.png`), png),
        ),
      );
      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const retryScanId = crypto.randomUUID();
        let firstBatchReached: (() => void) | null = null;
        const firstBatch = new Promise<void>((resolve) => {
          firstBatchReached = resolve;
        });
        const messages: Array<unknown> = [];
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(
          Reflect.apply(transformCallback, internals, [
            (rawMessage: unknown) => {
              if (typeof rawMessage !== 'object' || rawMessage === null || !('message' in rawMessage)) return;
              const message = Reflect.get(rawMessage, 'message');
              messages.push(message);
              if (
                typeof message === 'object' &&
                message !== null &&
                Reflect.get(message, 'scanId') === scanId &&
                Number(Reflect.get(message, 'committedCount')) > 0 &&
                Reflect.get(message, 'completed') === false
              ) {
                firstBatchReached?.();
              }
            },
          ]),
        );
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');

        await core.invoke('library_e2e_arm_scan_pause', { scanId });
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scan = core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        await firstBatch;
        const cancelAccepted = await core.invoke('library_cancel_scan', { scanId });
        const pauseReleased = await core.invoke('library_e2e_release_scan_pause', { scanId });
        let scanError: string | null = null;
        try {
          await scan;
        } catch (error: unknown) {
          scanError = String(error);
        } finally {
          await core.invoke('library_e2e_release_scan_pause', { scanId });
        }

        const firstProgress = messages.find(
          (message) =>
            typeof message === 'object' && message !== null && Reflect.get(message, 'scanId') === scanId,
        );
        const rootId = Reflect.get(firstProgress ?? {}, 'rootId');
        const cancelledPage =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        const retryFolderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const retryResult = await core.invoke('library_scan_folder', {
          folderGrantId: retryFolderGrantId,
          scanId: retryScanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const retryPage =
          typeof rootId === 'string'
            ? await core.invoke('library_browse_page', { rootId, offset: 0, limit: 300 })
            : null;
        return {
          cancelAccepted,
          cancelledPage,
          pauseReleased,
          retryPage,
          retryResult,
          scanError,
          scanId,
          retryScanId,
        };
      }, scanRoot);

      expect(outcome.cancelAccepted).toBe(true);
      expect(outcome.pauseReleased).toBe(true);
      expect(outcome.scanError).toContain('cancelled');
      expect(Reflect.get(outcome.cancelledPage ?? {}, 'total')).toBe(0);
      expect(Reflect.get(outcome.retryResult ?? {}, 'scanId')).toBe(outcome.retryScanId);
      expect(Reflect.get(outcome.retryResult ?? {}, 'discoveredCount')).toBe(257);
      expect(Reflect.get(outcome.retryPage ?? {}, 'total')).toBe(257);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('restores a returned file with its native identity and metadata', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-returned-'));
    const holdingRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-held-'));
    const sourcePath = join(scanRoot, 'keep.png');
    const heldPath = join(holdingRoot, 'keep.png');
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(sourcePath, png);
      const first = await browser.tauri.execute(async ({ core }, path) => {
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 1) {
          throw new TypeError('Initial scan did not return exactly one asset');
        }
        const assetId = Reflect.get(assets[0] ?? {}, 'assetId');
        const locationKey = Reflect.get(assets[0] ?? {}, 'locationKey');
        if (typeof assetId !== 'string' || typeof locationKey !== 'string') {
          throw new TypeError('Initial asset identity is malformed');
        }
        await core.invoke('library_update_classification', {
          payload: { assetId, rating: 5, favorite: true, label: 'red' },
        });
        await core.invoke('library_set_asset_note', {
          payload: { assetId, note: 'Persiste après retour' },
        });
        await core.invoke('library_rotate_asset', {
          payload: { assetId, direction: 'clockwise' },
        });
        return { assetId, locationKey, rootId };
      }, scanRoot);

      await rename(sourcePath, heldPath);
      const missing = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const page = await core.invoke('library_browse_page', {
            rootId: payload.rootId,
            offset: 0,
            limit: 10,
          });
          return { page, result };
        },
        { path: scanRoot, rootId: first.rootId },
      );
      expect(Reflect.get(missing.result ?? {}, 'rootId')).toBe(first.rootId);
      expect(Reflect.get(missing.result ?? {}, 'discoveredCount')).toBe(0);
      expect(Reflect.get(missing.page ?? {}, 'total')).toBe(0);

      await rename(heldPath, sourcePath);
      const returned = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const page = await core.invoke('library_browse_page', {
            rootId: payload.rootId,
            offset: 0,
            limit: 10,
          });
          const note = await core.invoke('library_read_asset_note', { assetId: payload.assetId });
          return { note, page, result };
        },
        { assetId: first.assetId, path: scanRoot, rootId: first.rootId },
      );
      expect(Reflect.get(returned.result ?? {}, 'rootId')).toBe(first.rootId);
      expect(Reflect.get(returned.page ?? {}, 'total')).toBe(1);
      const returnedAssets = Reflect.get(returned.page ?? {}, 'assets');
      expect(Array.isArray(returnedAssets)).toBe(true);
      if (!Array.isArray(returnedAssets)) throw new TypeError('Returned browse page is malformed');
      const asset = returnedAssets[0];
      expect(Reflect.get(asset ?? {}, 'assetId')).toBe(first.assetId);
      expect(Reflect.get(asset ?? {}, 'locationKey')).toBe(first.locationKey);
      expect(Reflect.get(asset ?? {}, 'rating')).toBe(5);
      expect(Reflect.get(asset ?? {}, 'favorite')).toBe(true);
      expect(Reflect.get(asset ?? {}, 'label')).toBe('red');
      expect(Reflect.get(asset ?? {}, 'missing')).toBe(false);
      expect(Reflect.get(asset ?? {}, 'quarterTurns')).toBe(1);
      expect(Reflect.get(returned.note ?? {}, 'note')).toBe('Persiste après retour');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
      await rm(holdingRoot, { recursive: true, force: true });
    }
  });

  it('automatically reconciles supported Windows watcher changes', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-watcher-'));
    const firstPath = join(scanRoot, 'first.png');
    const secondPath = join(scanRoot, 'second.png');
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(firstPath, png);
      const initial = await browser.tauri.execute(async ({ core }, path) => {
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      const initialAssets = Reflect.get(initial.page ?? {}, 'assets');
      if (!Array.isArray(initialAssets) || initialAssets.length !== 1) {
        throw new TypeError('Initial watcher fixture did not return exactly one asset');
      }
      const firstAssetId = Reflect.get(initialAssets[0] ?? {}, 'assetId');

      await writeFile(secondPath, png);
      const added = await browser.tauri.execute(async ({ core }, rootId) => {
        const deadline = Date.now() + 10_000;
        let page: unknown = null;
        while (Date.now() < deadline) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the asynchronous native watcher boundary with a bounded deadline.
          page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
          if (Reflect.get(page ?? {}, 'total') === 2) return page;
          // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the watcher debounce expires.
          await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
        }
        throw new Error(`Watcher did not add the image: ${JSON.stringify(page)}`);
      }, initial.rootId);
      const addedAssets = Reflect.get(added ?? {}, 'assets');
      expect(Array.isArray(addedAssets)).toBe(true);
      if (!Array.isArray(addedAssets)) throw new TypeError('Added watcher page is malformed');
      expect(
        addedAssets
          .map((asset) => String(Reflect.get(asset ?? {}, 'fileName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['first.png', 'second.png']);

      await rm(secondPath);
      const removed = await browser.tauri.execute(
        async ({ core }, payload) => {
          const deadline = Date.now() + 10_000;
          let page: unknown = null;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the asynchronous native watcher boundary with a bounded deadline.
            page = await core.invoke('library_browse_page', {
              rootId: payload.rootId,
              offset: 0,
              limit: 10,
            });
            if (Reflect.get(page ?? {}, 'total') === 1) return page;
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the watcher debounce expires.
            await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
          }
          throw new Error(`Watcher did not remove the image: ${JSON.stringify(page)}`);
        },
        { rootId: initial.rootId },
      );
      const removedAssets = Reflect.get(removed ?? {}, 'assets');
      expect(Array.isArray(removedAssets)).toBe(true);
      if (!Array.isArray(removedAssets)) throw new TypeError('Removed watcher page is malformed');
      expect(removedAssets).toHaveLength(1);
      expect(Reflect.get(removedAssets[0] ?? {}, 'assetId')).toBe(firstAssetId);
      expect(Reflect.get(removedAssets[0] ?? {}, 'fileName')).toBe('first.png');

      await browser.tauri.execute(async ({ core }, rootId) => {
        await core.invoke('library_e2e_inject_watch_overflow', { rootId });
      }, initial.rootId);
      const overflow = await browser.tauri.execute(async ({ core }, rootId) => {
        const deadline = Date.now() + 10_000;
        let snapshot: unknown = null;
        while (Date.now() < deadline) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Polls the feature-gated native rescan diagnostic with a bounded deadline.
          snapshot = await core.invoke('library_e2e_watch_snapshot');
          if (
            Reflect.get(snapshot ?? {}, 'rootId') === rootId &&
            Reflect.get(snapshot ?? {}, 'overflowRescan') === true &&
            Reflect.get(snapshot ?? {}, 'error') === null
          ) {
            return snapshot;
          }
          // oxlint-disable-next-line eslint/no-await-in-loop -- A short bounded backoff avoids busy polling while the full rescan finishes.
          await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
        }
        throw new Error(`Watcher overflow did not finish its full rescan: ${JSON.stringify(snapshot)}`);
      }, initial.rootId);
      expect(Reflect.get(overflow ?? {}, 'changedPathCount')).toBe(0);
      expect(Reflect.get(overflow ?? {}, 'discoveredCount')).toBe(1);
      expect(Reflect.get(overflow ?? {}, 'removedLocationCount')).toBe(0);
      expect(Number(Reflect.get(overflow ?? {}, 'snapshotRevision'))).toBeGreaterThan(0);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('indexes and previews AVIF, DDS, DNG RAW, JPEG 2000, JPEG XL, PSD, SVG, SVGZ and platform HEIC through the native worker process', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-modern-formats-'));
    try {
      const platformFixtures =
        process.platform === 'darwin' || process.platform === 'win32' || process.platform === 'linux'
          ? [
              writeFile(
                join(scanRoot, 'reference.heic'),
                Buffer.from(
                  (
                    await readFile(
                      join(process.cwd(), '../../tests/fixtures/macos-imageio-tiny.heic.b64'),
                      'utf8',
                    )
                  ).trim(),
                  'base64',
                ),
              ),
            ]
          : [];
      await Promise.all([
        writeFile(
          join(scanRoot, 'reference.jxl'),
          Buffer.from('/wowVBAJCAYBAHgASzhBPLY6Uf4ARx6ghbgnGkhFhBtxT6g+jjADkoQB', 'base64'),
        ),
        writeFile(
          join(scanRoot, 'reference.avif'),
          Buffer.from(
            'AAAAIGZ0eXBhdmlmAAAAAGF2aWZtaWYxbWlhZk1BMUEAAADrbWV0YQAAAAAAAAAhaGRscgAAAAAAAAAAcGljdAAAAAAAAAAAAAAAAAAAAAAOcGl0bQAAAAAAAQAAAB5pbG9jAAAAAEQAAAEAAQAAAAEAAAETAAAAJAAAAChpaW5mAAAAAAABAAAAGmluZmUCAAAAAAEAAGF2MDFDb2xvcgAAAABqaXBycAAAAEtpcGNvAAAAFGlzcGUAAAAAAAAAQAAAAEAAAAAQcGl4aQAAAAADCAgIAAAADGF2MUOBIAAAAAAAE2NvbHJuY2x4AAEAAgAAgAAAABdpcG1hAAAAAAAAAAEAAQQBAoMEAAAALG1kYXQSAAoGOBV//YJAMhgQAAC0UbTwxPOBGQHm72pfRNB5F8X+BlQ=',
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.svg'),
          '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><rect width="320" height="180" fill="#ffcc44"/></svg>',
          'utf8',
        ),
        writeFile(
          join(scanRoot, 'reference.dds'),
          Buffer.from(
            (
              await readFile(join(process.cwd(), '../../tests/fixtures/dds-dxt1-red-4x4.dds.b64'), 'utf8')
            ).trim(),
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.svgz'),
          Buffer.from(
            (
              await readFile(join(process.cwd(), '../../tests/fixtures/svgz-red-40x20.svgz.b64'), 'utf8')
            ).trim(),
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.dng'),
          Buffer.from(
            (
              await readFile(
                join(process.cwd(), '../../tests/fixtures/dng-embedded-preview-32x32.dng.b64'),
                'utf8',
              )
            ).trim(),
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.jp2'),
          Buffer.from(
            (
              await readFile(
                join(process.cwd(), '../../tests/fixtures/openjpeg-lossless-rgba-32x32.jp2.b64'),
                'utf8',
              )
            ).trim(),
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.j2k'),
          Buffer.from(
            (
              await readFile(
                join(process.cwd(), '../../tests/fixtures/openjpeg-lossy-rgb-512x384.j2k.b64'),
                'utf8',
              )
            ).trim(),
            'base64',
          ),
        ),
        writeFile(
          join(scanRoot, 'reference.psd'),
          Buffer.from(
            (
              await readFile(
                join(process.cwd(), '../../tests/fixtures/upstream-psd-0.3.5-rle-alpha.psd.b64'),
                'utf8',
              )
            ).trim(),
            'base64',
          ),
        ),
        ...platformFixtures,
      ]);

      const previews = await browser.tauri.execute(
        async ({ core }, fixture) => {
          // oxlint-disable-next-line unicorn/consistent-function-scoping -- Tauri serializes this closure into the WebView; helpers must remain self-contained.
          const delay = (milliseconds: number) =>
            new Promise<void>((resolve) => {
              window.setTimeout(resolve, milliseconds);
            });
          const waitForOutcome = async (jobId: string) => {
            const deadline = Date.now() + 20_000;
            while (Date.now() < deadline) {
              // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling observes the isolated worker outcome mirror.
              const outcome = await core.invoke('media_worker_e2e_job_outcome', { jobId });
              const type = Reflect.get(outcome ?? {}, 'type');
              if (type === 'finished') return outcome;
              if (type === 'failed')
                throw new Error(`Modern format preview failed: ${JSON.stringify(outcome)}`);
              // oxlint-disable-next-line eslint/no-await-in-loop -- Short backoff avoids busy polling across the process boundary.
              await delay(25);
            }
            throw new Error(`Timed out waiting for modern format preview ${jobId}`);
          };
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: fixture.path });
          const scan = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const rootId = Reflect.get(scan ?? {}, 'rootId');
          if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
          const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets) || assets.length !== fixture.expectedCount) {
            throw new TypeError(`Modern format scan is incomplete: ${JSON.stringify(page)}`);
          }
          await core.invoke('media_worker_poll_events', { maxEvents: 256 });
          const results: Array<unknown> = [];
          for (const asset of assets) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Each result is released before scheduling the next native lease.
            const jobId = await core.invoke('media_worker_submit_preview', {
              assetId: Reflect.get(asset ?? {}, 'assetId'),
              locationKey: Reflect.get(asset ?? {}, 'locationKey'),
              geometryRevision: Reflect.get(asset ?? {}, 'geometryRevision'),
              maxEdge: 128,
              priority: 'visible',
            });
            if (typeof jobId !== 'string') throw new TypeError('Preview job identifier is invalid');
            // oxlint-disable-next-line eslint/no-await-in-loop -- The isolated worker must finish before the next format is scheduled.
            const outcome = await waitForOutcome(jobId);
            results.push({
              fileName: Reflect.get(asset ?? {}, 'fileName'),
              mediaType: Reflect.get(asset ?? {}, 'mediaType'),
              outcome: Reflect.get(outcome ?? {}, 'type'),
            });
          }
          return results;
        },
        {
          expectedCount:
            process.platform === 'darwin' || process.platform === 'win32' || process.platform === 'linux'
              ? 10
              : 9,
          path: scanRoot,
        },
      );

      const expectedPreviews = [
        { fileName: 'reference.avif', mediaType: 'image/avif', outcome: 'finished' },
        { fileName: 'reference.dds', mediaType: 'image/vnd-ms.dds', outcome: 'finished' },
        { fileName: 'reference.dng', mediaType: 'image/x-adobe-dng', outcome: 'finished' },
        ...(process.platform === 'darwin' || process.platform === 'win32' || process.platform === 'linux'
          ? [{ fileName: 'reference.heic', mediaType: 'image/heic', outcome: 'finished' }]
          : []),
        { fileName: 'reference.j2k', mediaType: 'image/j2c', outcome: 'finished' },
        { fileName: 'reference.jp2', mediaType: 'image/jp2', outcome: 'finished' },
        { fileName: 'reference.jxl', mediaType: 'image/jxl', outcome: 'finished' },
        { fileName: 'reference.psd', mediaType: 'image/vnd.adobe.photoshop', outcome: 'finished' },
        { fileName: 'reference.svg', mediaType: 'image/svg+xml', outcome: 'finished' },
        { fileName: 'reference.svgz', mediaType: 'image/svg+xml', outcome: 'finished' },
      ];
      expect(
        previews.map((preview) => ({
          fileName: Reflect.get(preview ?? {}, 'fileName'),
          mediaType: Reflect.get(preview ?? {}, 'mediaType'),
          outcome: Reflect.get(preview ?? {}, 'outcome'),
        })),
      ).toEqual(expectedPreviews);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('rejects corrupt and stale previews, restarts explicitly, and preserves source bytes', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-corrupt-preview-'));
    const corruptPath = join(scanRoot, 'corrupt.png');
    try {
      const validPng = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      const corruptPng = Buffer.from(validPng.subarray(0, validPng.length - 12));
      await Promise.all([
        writeFile(join(scanRoot, 'valid.png'), validPng),
        writeFile(join(scanRoot, 'replacement.png'), validPng),
        writeFile(corruptPath, corruptPng),
      ]);

      const outcome = await browser.tauri.execute(async ({ core }, path) => {
        // oxlint-disable-next-line unicorn/consistent-function-scoping -- Tauri serializes this closure into the WebView; helpers must remain self-contained.
        const delay = (milliseconds: number) =>
          new Promise<void>((resolve) => {
            window.setTimeout(resolve, milliseconds);
          });
        const eventForJob = async (jobId: string, expectedType: 'jobFailed' | 'jobFinished') => {
          const deadline = Date.now() + 10_000;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling observes the test-only non-consuming outcome mirror.
            const jobOutcome = await core.invoke('media_worker_e2e_job_outcome', { jobId });
            if (typeof jobOutcome === 'object' && jobOutcome !== null) {
              const expectedOutcome = expectedType === 'jobFailed' ? 'failed' : 'finished';
              if (Reflect.get(jobOutcome, 'type') === expectedOutcome) return jobOutcome;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short backoff avoids busy-polling the worker process.
            await delay(25);
          }
          throw new Error(`Timed out waiting for ${expectedType}`);
        };
        const waitUntilReady = async () => {
          const deadline = Date.now() + 10_000;
          let lastStatus: unknown = null;
          while (Date.now() < deadline) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Worker readiness is an asynchronous process boundary with a fixed deadline.
            const status = await core.invoke('media_worker_status');
            lastStatus = status;
            if (
              typeof status === 'object' &&
              status !== null &&
              Reflect.get(status, 'available') === true &&
              ['ready', 'busy'].includes(String(Reflect.get(status, 'health')))
            ) {
              return status;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- A short backoff avoids busy-polling the supervisor.
            await delay(25);
          }
          throw new Error(`Timed out waiting for the media worker: ${JSON.stringify(lastStatus)}`);
        };

        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scanResult = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(scanResult ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets)) throw new TypeError('Browse did not return assets');
        const corrupt = assets.find((asset) => Reflect.get(asset ?? {}, 'fileName') === 'corrupt.png');
        const valid = assets.find((asset) => Reflect.get(asset ?? {}, 'fileName') === 'valid.png');
        const replacement = assets.find(
          (asset) => Reflect.get(asset ?? {}, 'fileName') === 'replacement.png',
        );
        if (!corrupt || !valid || !replacement) throw new TypeError('Preview fixtures were not indexed');

        await core.invoke('media_worker_poll_events', { maxEvents: 256 });
        const before = await waitUntilReady();
        const corruptJobId = await core.invoke('media_worker_submit_preview', {
          assetId: Reflect.get(corrupt, 'assetId'),
          locationKey: Reflect.get(corrupt, 'locationKey'),
          geometryRevision: Reflect.get(corrupt, 'geometryRevision'),
          maxEdge: 160,
          priority: 'visible',
        });
        if (typeof corruptJobId !== 'string') throw new TypeError('Corrupt preview job id is invalid');
        const failure = await eventForJob(corruptJobId, 'jobFailed');

        const restarting = await core.invoke('media_worker_restart');
        const after = await waitUntilReady();
        const validJobId = await core.invoke('media_worker_submit_preview', {
          assetId: Reflect.get(valid, 'assetId'),
          locationKey: Reflect.get(valid, 'locationKey'),
          geometryRevision: Reflect.get(valid, 'geometryRevision'),
          maxEdge: 160,
          priority: 'visible',
        });
        if (typeof validJobId !== 'string') throw new TypeError('Valid preview job id is invalid');
        const finished = await eventForJob(validJobId, 'jobFinished');
        const leaseId = Reflect.get(
          Reflect.get(Reflect.get(finished, 'result') ?? {}, 'lease') ?? {},
          'leaseId',
        );
        if (typeof leaseId === 'string') await core.invoke('media_worker_release_lease', { leaseId });
        const staleRejected = await core.invoke('media_worker_e2e_reject_stale_preview', {
          assetId: Reflect.get(valid, 'assetId'),
          locationKey: Reflect.get(valid, 'locationKey'),
          replacementAssetId: Reflect.get(replacement, 'assetId'),
          replacementLocationKey: Reflect.get(replacement, 'locationKey'),
          geometryRevision: Reflect.get(valid, 'geometryRevision'),
        });

        if (typeof restarting !== 'object' || restarting === null) {
          throw new TypeError('Restart status payload is invalid');
        }
        return {
          afterGeneration: Number(Reflect.get(after, 'workerGeneration')),
          beforeGeneration: Number(Reflect.get(before, 'workerGeneration')),
          beforeRestartCount: Number(Reflect.get(before, 'restartCount')),
          failureCode: Reflect.get(failure, 'code'),
          failureRetryable: Reflect.get(failure, 'retryable'),
          finishedType: Reflect.get(finished, 'type'),
          restartingRestartCount: Number(Reflect.get(restarting, 'restartCount')),
          staleRejected,
        };
      }, scanRoot);

      expect(outcome.failureCode).toBe('decodeFailed');
      expect(outcome.failureRetryable).toBe(false);
      expect(outcome.finishedType).toBe('finished');
      expect(outcome.restartingRestartCount).toBeGreaterThan(outcome.beforeRestartCount);
      expect(outcome.afterGeneration).toBeGreaterThan(outcome.beforeGeneration);
      expect(outcome.staleRejected).toBe(true);
      expect(await readFile(corruptPath)).toEqual(corruptPng);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('previews, executes, and refreshes a native batch rename through the real inspector UI', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await openNativeRenameFromSelection(browseLocationKeys(scan.page));
      await expect($('[data-testid="rename-panel"]')).toHaveText(
        expect.stringContaining('Renommer 2 images'),
      );
      const template = $('[data-testid="rename-template"]');
      await template.setValue('renamed-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);

      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['renamed-01.png', 'renamed-02.png']);

      const undoPreview = $('[data-testid="rename-undo-preview"]');
      await expect(undoPreview).toBeEnabled();
      await undoPreview.click();
      await expect($('[data-testid="rename-panel"]')).toHaveText(
        expect.stringContaining('Aperçu du rétablissement'),
      );
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await expect($('[data-testid="rename-preview-list"]')).toHaveText(
        expect.stringContaining('before-a.png'),
      );
      expect((await readdir(scanRoot)).toSorted()).toEqual(['renamed-01.png', 'renamed-02.png']);

      const undoConfirm = $('[data-testid="rename-undo-confirm"]');
      await expect(undoConfirm).toBeDisplayed();
      await undoConfirm.click();
      await $('[data-testid="rename-undo-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);
      await $('[data-testid="rename-close"]').click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('before-a.png');

      const refreshed = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 }),
        scan.rootId,
      );
      const beforeAssets = Reflect.get(scan.page ?? {}, 'assets');
      const afterAssets = Reflect.get(refreshed ?? {}, 'assets');
      expect(Array.isArray(beforeAssets)).toBe(true);
      expect(Array.isArray(afterAssets)).toBe(true);
      if (!Array.isArray(beforeAssets) || !Array.isArray(afterAssets)) {
        throw new TypeError('Browse assets are unavailable');
      }
      expect(afterAssets.map((asset) => Reflect.get(asset ?? {}, 'fileName'))).toEqual([
        'before-a.png',
        'before-b.png',
      ]);
      const afterLocationKeys = afterAssets
        .map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')))
        .toSorted((left, right) => left.localeCompare(right));
      const beforeLocationKeys = beforeAssets
        .map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')))
        .toSorted((left, right) => left.localeCompare(right));
      expect(afterLocationKeys).toEqual(beforeLocationKeys);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('resumes an interrupted native rename from the inspector history action', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-resume-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await openNativeRenameFromSelection(browseLocationKeys(scan.page));
      const template = $('[data-testid="rename-template"]');
      await template.setValue('resumed-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-error"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);
      const interrupted = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('rename_operations_list', { payload: { rootId, limit: 25 } }),
        scan.rootId,
      );
      const operations = Reflect.get(interrupted ?? {}, 'operations');
      expect(Array.isArray(operations)).toBe(true);
      if (!Array.isArray(operations)) throw new TypeError('Rename history is unavailable');
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).toContain(
        'resume',
      );
      const resumeOperation = operations.find(
        (operation) => Reflect.get(operation ?? {}, 'availableAction') === 'resume',
      );
      const interruptedOperationId = Reflect.get(resumeOperation ?? {}, 'operationId');
      if (typeof interruptedOperationId !== 'string') {
        throw new TypeError('Interrupted rename operation identifier is unavailable');
      }
      const report = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('rename_operation_report', { payload }),
        { rootId: scan.rootId, operationId: interruptedOperationId },
      );
      expect(Reflect.get(report ?? {}, 'entryCount')).toBe(2);
      const reportEntries = Reflect.get(report ?? {}, 'entries');
      expect(Array.isArray(reportEntries)).toBe(true);
      if (!Array.isArray(reportEntries)) throw new TypeError('Native rename report is malformed');
      expect(
        reportEntries
          .map((entry) => String(Reflect.get(entry ?? {}, 'sourceName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['before-a.png', 'before-b.png']);
      expect(
        reportEntries
          .map((entry) => String(Reflect.get(entry ?? {}, 'targetName')))
          .toSorted((left, right) => left.localeCompare(right)),
      ).toEqual(['resumed-01.png', 'resumed-02.png']);
      const encodedReport = JSON.stringify(report).toLowerCase();
      for (const forbidden of ['path', 'fingerprint', 'failure', 'planhash', 'analysishash', '.iv-stage']) {
        expect(encodedReport).not.toContain(forbidden);
      }

      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="rename-history-resume"]').waitForDisplayed({ timeout: 15_000 });
      await $('[data-testid="rename-history-resume"]').click();
      await $('[data-testid="rename-report-count"]').waitForDisplayed({ timeout: 15_000 });
      await expect($$('[data-testid="rename-report-row"]')).toBeElementsArrayOfSize(2);
      await $('[data-testid="rename-resume-confirm"]').click();
      await $('[data-testid="rename-resume-complete"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['resumed-01.png', 'resumed-02.png']);
      await $('[data-testid="rename-close"]').click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('resumed-01.png');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('indexes ten thousand images and keeps Grid to Focus native state bounded', async function () {
    this.timeout(180_000);
    await browser.setTimeout({ script: 120_000 });
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-10k-'));
    try {
      await writeTinyPngCorpus(scanRoot, 10_000);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const startedAt = performance.now();
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const scanResult = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const scanElapsedMs = performance.now() - startedAt;
        const rootId = Reflect.get(scanResult ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');

        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 512 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 512) {
          throw new TypeError('Browse did not return the bounded 512-asset window');
        }
        return {
          assets,
          discoveredCount: Reflect.get(scanResult ?? {}, 'discoveredCount'),
          pageAssetCount: assets.length,
          pageTotal: Reflect.get(page ?? {}, 'total'),
          rootId,
          scanElapsedMs,
        };
      }, scanRoot);

      const active = scan.assets.at(-1);
      const groupMember = scan.assets.at(-2);
      if (!active) throw new TypeError('Focus asset is unavailable');
      if (!groupMember) throw new TypeError('Canvas group member is unavailable');
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: payload.total,
              offset: 0,
              assets: payload.assets,
              issues: [],
            },
          ]);
          Reflect.apply(selectLocation, bridge, [payload.activeLocationKey]);
          Reflect.apply(selectLocation, bridge, [payload.groupLocationKey, 'toggle']);
          Reflect.apply(selectLocation, bridge, [payload.activeLocationKey, 'activate']);
        },
        {
          activeLocationKey: String(Reflect.get(active ?? {}, 'locationKey')),
          assets: scan.assets,
          groupLocationKey: String(Reflect.get(groupMember ?? {}, 'locationKey')),
          rootId: scan.rootId,
          rootPath: scanRoot,
          total: scan.pageTotal,
        },
      );

      const app = $('[data-testid="atlas-app"]');
      const gridStartedAt = performance.now();
      await $('[data-testid="layout-grid"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      const grid = await waitForNativeInstanceCount(512);
      const gridElapsedMs = performance.now() - gridStartedAt;
      const { gridVisibility, gridWindow } = await browser.tauri.execute(async ({ core }) => ({
        gridVisibility: await core.invoke('viewport_visibility_snapshot'),
        gridWindow: await core.invoke('viewport_page_window', { pageSize: 512, maxPages: 2 }),
      }));

      const canvasStartedAt = performance.now();
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      const activeLocationKey = String(Reflect.get(active ?? {}, 'locationKey'));
      const groupLocationKey = String(Reflect.get(groupMember ?? {}, 'locationKey'));
      const nativeCanvasCommit = await browser.tauri.execute(
        async ({ core }, payload) => {
          const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
          if (!viewport) throw new TypeError('Canvas viewport is unavailable');
          const startX = viewport.clientWidth * 0.5;
          const startY = viewport.clientHeight * 0.5;
          await core.invoke('viewport_apply_input', {
            batch: {
              events: [{ type: 'zoom', x: startX, y: startY, deltaLog2: 6 }],
            },
          });
          await core.invoke('viewport_reveal_item', { payload: { itemId: payload.anchorLocationKey } });
          const picked = await core.invoke('viewport_pick', { payload: { x: startX, y: startY } });
          if (Reflect.get(picked ?? {}, 'itemId') !== payload.anchorLocationKey) {
            throw new TypeError(
              `Canvas scene did not expose the revealed asset at the viewport centre (picked ${String(Reflect.get(picked ?? {}, 'itemId'))})`,
            );
          }
          const inputResult = await core.invoke('viewport_apply_input', {
            batch: {
              events: [
                { type: 'pointerDown', x: startX, y: startY },
                { type: 'pointerMove', x: startX + 80, y: startY + 40, dtMs: 16 },
                { type: 'pointerUp' },
              ],
            },
          });
          const commit = Reflect.get(inputResult ?? {}, 'canvasPositionCommit');
          const anchorItemId = Reflect.get(commit ?? {}, 'anchorItemId');
          const positions = Reflect.get(commit ?? {}, 'positions');
          const committedIds = Array.isArray(positions)
            ? positions.map((position) => String(Reflect.get(position ?? {}, 'itemId')))
            : [];
          if (
            anchorItemId !== payload.anchorLocationKey ||
            !Array.isArray(positions) ||
            positions.length < payload.locationKeys.length ||
            payload.locationKeys.some((locationKey) => !committedIds.includes(locationKey)) ||
            positions.some((position) => !Array.isArray(Reflect.get(position ?? {}, 'rect')))
          ) {
            throw new TypeError('Native Canvas input did not produce the expected group commit');
          }
          const persisted = await core.invoke('library_set_canvas_positions', {
            payload: {
              rootId: payload.rootId,
              positions: positions.map((position) => ({
                locationKey: Reflect.get(position, 'itemId'),
                rect: Reflect.get(position, 'rect'),
              })),
            },
          });
          return { commit, persisted };
        },
        {
          anchorLocationKey: activeLocationKey,
          locationKeys: [groupLocationKey, activeLocationKey],
          rootId: scan.rootId,
        },
      );
      const persistedCanvasPositions = Reflect.get(nativeCanvasCommit.persisted ?? {}, 'positions');
      if (!Array.isArray(persistedCanvasPositions)) {
        throw new TypeError('Native Canvas group was not persisted');
      }
      const persistedPositionsByLocation = new Map(
        persistedCanvasPositions.map((position) => [
          String(Reflect.get(position ?? {}, 'locationKey')),
          Reflect.get(position ?? {}, 'rect'),
        ]),
      );
      const persistedCanvasRect = persistedPositionsByLocation.get(activeLocationKey);
      const persistedGroupRect = persistedPositionsByLocation.get(groupLocationKey);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: payload.total,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const canvasRect = payload.positions.find(
                  (position) => position.locationKey === String(Reflect.get(asset, 'locationKey')),
                )?.rect;
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
          Reflect.apply(selectLocation, bridge, [payload.anchorLocationKey]);
          Reflect.apply(selectLocation, bridge, [payload.groupLocationKey, 'toggle']);
          Reflect.apply(selectLocation, bridge, [payload.anchorLocationKey, 'activate']);
        },
        {
          anchorLocationKey: activeLocationKey,
          assets: scan.assets,
          groupLocationKey,
          positions: persistedCanvasPositions,
          rootId: scan.rootId,
          rootPath: scanRoot,
          total: scan.pageTotal,
        },
      );
      const canvasPosition = Array.isArray(persistedCanvasRect) ? persistedCanvasRect.map(Number) : [];
      const groupCanvasPosition = Array.isArray(persistedGroupRect) ? persistedGroupRect.map(Number) : [];
      expect(canvasPosition).toHaveLength(4);
      expect(canvasPosition.every(Number.isFinite)).toBe(true);
      expect(groupCanvasPosition).toHaveLength(4);
      expect(groupCanvasPosition.every(Number.isFinite)).toBe(true);
      expect(canvasDisplayedEdgeGap(canvasPosition, groupCanvasPosition)).toBeGreaterThanOrEqual(23.9);
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      let canvas: unknown = null;
      let canvasWindow: unknown = null;
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) => ({
            benchmark: await core.invoke('viewport_benchmark_snapshot'),
            window: await core.invoke('viewport_page_window', { pageSize: 512, maxPages: 2 }),
          }));
          canvas = snapshot.benchmark;
          canvasWindow = snapshot.window;
          return (
            Number(Reflect.get(canvasWindow ?? {}, 'offset')) > 0 &&
            Number(Reflect.get(canvas ?? {}, 'instanceCount')) > 512
          );
        },
        {
          timeout: 5_000,
          interval: 50,
          timeoutMsg: 'Canvas did not load a deep virtual window',
        },
      );
      const canvasElapsedMs = performance.now() - canvasStartedAt;

      const focusStartedAt = performance.now();
      await $('[data-testid="layout-focus"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'focus');
      await waitForNativeInstanceCount(1);
      // The public navigation target wraps the actual tooltip button in Photo.
      // The embedded WebDriver uses element.click(), so click the interactive child.
      const focusNext = $('[data-testid="active-image-next"] button');
      await expect(focusNext).toBeEnabled();
      await activateDesktopE2EApp();
      await focusNext.click();
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00512.png');
      const focus = await waitForNativeInstanceCount(1);
      const benchmark = await waitForFocusIdleBenchmark(3);
      const focusElapsedMs = performance.now() - focusStartedAt;
      const { accessibility } = await browser.tauri.execute(async ({ core }) => ({
        accessibility: await core.invoke('viewport_accessibility_snapshot'),
      }));

      const outcome = {
        accessibility,
        benchmark,
        canvas,
        canvasElapsedMs,
        canvasWindow,
        discoveredCount: scan.discoveredCount,
        focus,
        focusElapsedMs,
        grid,
        gridElapsedMs,
        gridVisibility,
        gridWindow,
        pageAssetCount: scan.pageAssetCount,
        pageTotal: scan.pageTotal,
        scanElapsedMs: scan.scanElapsedMs,
      };

      expect(outcome.discoveredCount).toBe(10_000);
      expect(outcome.pageTotal).toBe(10_000);
      expect(outcome.pageAssetCount).toBe(512);
      expect(Reflect.get(outcome.gridWindow ?? {}, 'total')).toBe(10_000);
      expect(Reflect.get(outcome.gridWindow ?? {}, 'virtualized')).toBe(true);
      expect(Number(Reflect.get(outcome.gridWindow ?? {}, 'limit'))).toBeLessThanOrEqual(1024);
      expect(Reflect.get(outcome.canvasWindow ?? {}, 'total')).toBe(10_000);
      expect(Reflect.get(outcome.canvasWindow ?? {}, 'virtualized')).toBe(true);
      expect(Number(Reflect.get(outcome.canvasWindow ?? {}, 'offset'))).toBeGreaterThan(0);
      expect(Number(Reflect.get(outcome.canvasWindow ?? {}, 'limit'))).toBe(1_024);
      expect(Array.isArray(Reflect.get(outcome.gridVisibility ?? {}, 'visibleItemIds'))).toBe(true);
      expect(Number(Reflect.get(outcome.grid ?? {}, 'instanceCount'))).toBe(512);
      expect(Number(Reflect.get(outcome.canvas ?? {}, 'instanceCount'))).toBeGreaterThanOrEqual(1_024);
      expect(Number(Reflect.get(outcome.canvas ?? {}, 'instanceCount'))).toBeLessThanOrEqual(1_026);
      expect(Number(Reflect.get(outcome.focus ?? {}, 'instanceCount'))).toBe(1);
      expect(Reflect.get(outcome.accessibility ?? {}, 'totalAssets')).toBe(10_000);
      const nodes = Reflect.get(outcome.accessibility ?? {}, 'nodes');
      expect(Array.isArray(nodes)).toBe(true);
      expect(Array.isArray(nodes) ? nodes.length : Number.POSITIVE_INFINITY).toBeLessThanOrEqual(256);
      expect(Array.isArray(nodes) && nodes.some((node) => Reflect.get(node ?? {}, 'focused') === true)).toBe(
        true,
      );
      expect(Number(Reflect.get(outcome.benchmark ?? {}, 'instanceCount'))).toBe(1);
      const frameP95Ms = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuP95Ms'));
      const frameP99Ms = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuP99Ms'));
      const frameMaxMs = Number(Reflect.get(outcome.benchmark ?? {}, 'frameCpuMaxMs'));
      expect(frameP95Ms).toBeLessThanOrEqual(frameP99Ms);
      expect(frameP99Ms).toBeLessThanOrEqual(frameMaxMs);
      expect(frameP95Ms).toBeLessThanOrEqual(8.34);
      expect(frameMaxMs).toBeLessThanOrEqual(50);
      expect(outcome.scanElapsedMs).toBeLessThan(30_000);
      expect(outcome.gridElapsedMs).toBeLessThan(5_000);
      expect(outcome.canvasElapsedMs).toBeLessThan(5_000);
      expect(outcome.focusElapsedMs).toBeLessThan(5_000);

      await browser.execute(() => {
        const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
        listbox.focus();
      });
      await browser.keys('ArrowRight');
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00513.png');
      let focusedSemantics: unknown = null;
      await browser.waitUntil(
        async () => {
          focusedSemantics = await browser.execute(() => {
            const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
            if (!(listbox instanceof HTMLElement)) throw new TypeError('Viewport listbox is unavailable');
            const activeDescendant = listbox.getAttribute('aria-activedescendant');
            const option = activeDescendant ? document.getElementById(activeDescendant) : null;
            return {
              activeDescendant,
              activeElementIsListbox: document.activeElement === listbox,
              optionBelongsToListbox: option ? listbox.contains(option) : false,
              optionLabel: option?.getAttribute('aria-label') ?? null,
              positionInSet: option?.getAttribute('aria-posinset') ?? null,
              selected: option?.getAttribute('aria-selected') ?? null,
              setSize: option?.getAttribute('aria-setsize') ?? null,
            };
          });
          return Reflect.get(focusedSemantics ?? {}, 'positionInSet') === '514';
        },
        {
          timeout: 5_000,
          interval: 100,
          timeoutMsg: `Virtual accessibility focus did not follow keyboard navigation: ${JSON.stringify(focusedSemantics)}`,
        },
      );
      expect(Reflect.get(focusedSemantics ?? {}, 'activeElementIsListbox')).toBe(true);
      expect(Reflect.get(focusedSemantics ?? {}, 'optionBelongsToListbox')).toBe(true);
      expect(Reflect.get(focusedSemantics ?? {}, 'optionLabel')).toEqual(
        expect.stringContaining('image-00513.png'),
      );
      expect(Reflect.get(focusedSemantics ?? {}, 'selected')).toBe('true');
      expect(Reflect.get(focusedSemantics ?? {}, 'setSize')).toBe('10000');
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('selects a Canvas cluster with a native lasso and leaves a distant image out', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-lasso-'));
    try {
      await writeTinyPngCorpus(scanRoot, 3);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 3) {
          throw new TypeError('Lasso fixture did not return three browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const nearA = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const nearB = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const distant = String(Reflect.get(scan.assets[2] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: nearA, rect: [0, 0, 120, 80] },
        { locationKey: nearB, rect: [144, 0, 120, 80] },
        { locationKey: distant, rect: [8_000, 8_000, 120, 80] },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 3,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await browser.waitUntil(
        async () => {
          const visibility = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_visibility_snapshot'),
          );
          const visibleItemIds = Reflect.get(visibility ?? {}, 'visibleItemIds');
          return (
            Array.isArray(visibleItemIds) &&
            visibleItemIds.includes(nearA) &&
            visibleItemIds.includes(nearB) &&
            !visibleItemIds.includes(distant)
          );
        },
        {
          timeout: 5_000,
          interval: 50,
          timeoutMsg: 'Canvas scene did not isolate the nearby cluster from the distant image',
        },
      );

      const selection = await browser.tauri.execute(async ({ core }) => {
        const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
        if (!viewport) throw new TypeError('Canvas viewport is unavailable');
        const endX = Math.max(viewport.clientWidth - 12, 24);
        const endY = Math.max(viewport.clientHeight - 12, 24);
        const inputResult = await core.invoke('viewport_apply_input', {
          batch: {
            events: [
              { type: 'pointerDown', x: 12, y: 12 },
              { type: 'pointerMove', x: endX, y: endY, dtMs: 16 },
              { type: 'pointerUp' },
            ],
          },
        });
        return Reflect.get(inputResult ?? {}, 'canvasSelectionCommit');
      });
      const rawItemIds = Reflect.get(selection ?? {}, 'itemIds');
      const itemIds = Array.isArray(rawItemIds) ? rawItemIds.map((itemId) => String(itemId)) : [];
      expect(itemIds).toEqual(expect.arrayContaining([nearA, nearB]));
      expect(itemIds).not.toContain(distant);
      expect(itemIds).toHaveLength(2);

      await browser.execute((locationKeys) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
        if (typeof selectLocationSet !== 'function') throw new TypeError('Missing selectLocationSet bridge');
        Reflect.apply(selectLocationSet, bridge, [locationKeys]);
      }, itemIds);

      let selectedCount = 0;
      await browser.waitUntil(
        async () => {
          const accessibility = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_accessibility_snapshot'),
          );
          const nodes = Reflect.get(accessibility ?? {}, 'nodes');
          selectedCount = Array.isArray(nodes)
            ? nodes.filter((node) => Reflect.get(node ?? {}, 'selected') === true).length
            : 0;
          return selectedCount === 2;
        },
        {
          timeout: 5_000,
          interval: 50,
          timeoutMsg: `Canvas lasso did not mark two selected native nodes (got ${selectedCount})`,
        },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('drops onto an occupied Canvas neighbour without moving a distant cluster', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-canvas-drop-'));
    const hostRect: [number, number, number, number] = [0, 0, 120, 80];
    const incomingRect: [number, number, number, number] = [80, 0, 120, 80];
    const distantRect: [number, number, number, number] = [8_000, 8_000, 120, 80];
    try {
      await writeTinyPngCorpus(scanRoot, 3);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 3) {
          throw new TypeError('Canvas drop fixture did not return three browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const host = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const incoming = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const distant = String(Reflect.get(scan.assets[2] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: host, rect: hostRect },
        { locationKey: incoming, rect: incomingRect },
        { locationKey: distant, rect: distantRect },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 3,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.execute((locationKey) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
        if (typeof selectLocationSet !== 'function') throw new TypeError('Missing selectLocationSet bridge');
        Reflect.apply(selectLocationSet, bridge, [[locationKey]]);
      }, incoming);
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(incoming);

      const dropped = await browser.tauri.execute(
        async ({ core }, payload) => {
          const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
          if (!viewport) throw new TypeError('Canvas viewport is unavailable');
          const startX = viewport.clientWidth * 0.5;
          const startY = viewport.clientHeight * 0.5;
          await core.invoke('viewport_apply_input', {
            batch: { events: [{ type: 'zoom', x: startX, y: startY, deltaLog2: 6 }] },
          });
          await core.invoke('viewport_reveal_item', { payload: { itemId: payload.incomingLocationKey } });
          const picked = await core.invoke('viewport_pick', { payload: { x: startX, y: startY } });
          if (Reflect.get(picked ?? {}, 'itemId') !== payload.incomingLocationKey) {
            throw new TypeError(
              `Canvas scene did not expose the incoming asset at the viewport centre (picked ${String(Reflect.get(picked ?? {}, 'itemId'))})`,
            );
          }
          const destX = Math.max(24, startX - 360);
          const inputResult = await core.invoke('viewport_apply_input', {
            batch: {
              events: [
                { type: 'pointerDown', x: startX, y: startY },
                { type: 'pointerMove', x: destX, y: startY + 12, dtMs: 16 },
                { type: 'pointerUp' },
              ],
            },
          });
          return Reflect.get(inputResult ?? {}, 'canvasPositionCommit');
        },
        { incomingLocationKey: incoming },
      );

      const droppedPositions = Reflect.get(dropped ?? {}, 'positions');
      const droppedIds = Array.isArray(droppedPositions)
        ? droppedPositions.map((position) => String(Reflect.get(position ?? {}, 'itemId')))
        : [];
      if (Reflect.get(dropped ?? {}, 'anchorItemId') !== incoming || !droppedIds.includes(host)) {
        throw new TypeError(`Occupied Canvas drop did not move the neighbour: ${JSON.stringify(dropped)}`);
      }
      expect(droppedIds).not.toContain(distant);

      await applyCanvasNativeCommit(dropped);
      await browser.waitUntil(
        async () => {
          const rects = await readLibraryCanvasRects();
          const currentHost = rects[host];
          const currentIncoming = rects[incoming];
          const currentDistant = rects[distant];
          return Boolean(
            currentHost &&
            currentIncoming &&
            currentDistant &&
            !canvasRectsClose(currentHost, hostRect) &&
            canvasDisplayedEdgeGap(currentHost, currentIncoming) >= 23.4 &&
            canvasRectsClose(currentDistant, distantRect),
          );
        },
        {
          timeout: 5_000,
          timeoutMsg:
            'Occupied Canvas drop did not separate the neighbourhood while leaving the distant cluster',
        },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('restores an overlapping Canvas catalog without moving a distant cluster', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-canvas-restore-'));
    const panoramaRect: [number, number, number, number] = [0, 0, 400, 70];
    const portraitRect: [number, number, number, number] = [20, 10, 60, 240];
    const squareRect: [number, number, number, number] = [40, 20, 120, 120];
    const distantRect: [number, number, number, number] = [8_000, 8_000, 140, 90];
    try {
      await writeTinyPngCorpus(scanRoot, 4);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 4) {
          throw new TypeError('Canvas restore fixture did not return four browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const panorama = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const portrait = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const square = String(Reflect.get(scan.assets[2] ?? {}, 'locationKey'));
      const distant = String(Reflect.get(scan.assets[3] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: panorama, rect: panoramaRect },
        { locationKey: portrait, rect: portraitRect },
        { locationKey: square, rect: squareRect },
        { locationKey: distant, rect: distantRect },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 4,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.execute((locationKey) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
        if (typeof selectLocationSet !== 'function') throw new TypeError('Missing selectLocationSet bridge');
        Reflect.apply(selectLocationSet, bridge, [[locationKey]]);
      }, panorama);
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(panorama);

      const stored = await readLibraryCanvasRects();
      const storedPanorama = stored[panorama];
      const storedPortrait = stored[portrait];
      const storedSquare = stored[square];
      const storedDistant = stored[distant];
      if (!storedPanorama || !storedPortrait || !storedSquare || !storedDistant) {
        throw new TypeError('Canvas restore fixture lost persisted catalogue rects');
      }
      expect(canvasRectsClose(storedPanorama, panoramaRect)).toBe(true);
      expect(canvasRectsClose(storedPortrait, portraitRect)).toBe(true);
      expect(canvasRectsClose(storedSquare, squareRect)).toBe(true);
      expect(canvasRectsClose(storedDistant, distantRect)).toBe(true);
      expect(canvasRectsOverlap(storedPanorama, storedPortrait)).toBe(true);
      expect(canvasRectsOverlap(storedPanorama, storedSquare)).toBe(true);

      await browser.tauri.execute(async ({ core }) => {
        const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
        if (!viewport) throw new TypeError('Canvas viewport is unavailable');
        await core.invoke('viewport_apply_input', {
          batch: {
            events: [
              { type: 'zoom', x: viewport.clientWidth * 0.5, y: viewport.clientHeight * 0.5, deltaLog2: 6 },
            ],
          },
        });
      });
      await revealAndPickNativeCanvasItem(panorama);
      await revealAndPickNativeCanvasItem(portrait);
      await revealAndPickNativeCanvasItem(square);
      await revealAndPickNativeCanvasItem(distant);

      const storedAfter = await readLibraryCanvasRects();
      expect(canvasRectsClose(storedAfter[distant] ?? [], distantRect)).toBe(true);
      expect(canvasRectsOverlap(storedAfter[panorama] ?? [], storedAfter[portrait] ?? [])).toBe(true);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('pans and zooms a Canvas without rewriting packed positions', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-canvas-pan-'));
    const nearARect: [number, number, number, number] = [0, 0, 120, 80];
    const nearBRect: [number, number, number, number] = [144, 0, 120, 80];
    const distantRect: [number, number, number, number] = [8_000, 8_000, 120, 80];
    try {
      await writeTinyPngCorpus(scanRoot, 3);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 3) {
          throw new TypeError('Canvas pan fixture did not return three browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const nearA = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const nearB = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const distant = String(Reflect.get(scan.assets[2] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: nearA, rect: nearARect },
        { locationKey: nearB, rect: nearBRect },
        { locationKey: distant, rect: distantRect },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 3,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.execute((locationKey) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
        if (typeof selectLocationSet !== 'function') throw new TypeError('Missing selectLocationSet bridge');
        Reflect.apply(selectLocationSet, bridge, [[locationKey]]);
      }, nearA);
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(nearA);
      await browser.tauri.execute(async ({ core }) => {
        const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
        if (!viewport) throw new TypeError('Canvas viewport is unavailable');
        await core.invoke('viewport_apply_input', {
          batch: {
            events: [
              { type: 'zoom', x: viewport.clientWidth * 0.5, y: viewport.clientHeight * 0.5, deltaLog2: 6 },
            ],
          },
        });
      });
      await revealAndPickNativeCanvasItem(nearA);

      const before = await readLibraryCanvasRects();
      if (!before[nearA] || !before[nearB] || !before[distant]) {
        throw new TypeError('Canvas pan fixture lost persisted catalogue rects');
      }
      expect(canvasRectsClose(before[nearA] ?? [], nearARect)).toBe(true);
      expect(canvasRectsClose(before[nearB] ?? [], nearBRect)).toBe(true);
      expect(canvasRectsClose(before[distant] ?? [], distantRect)).toBe(true);

      const panResult = await browser.tauri.execute(async ({ core }) => {
        const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
        if (!viewport) throw new TypeError('Canvas viewport is unavailable');
        const beforeInput = await core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'tick', dtMs: 0 }] },
        });
        const inputResult = await core.invoke('viewport_apply_input', {
          batch: {
            events: [
              { type: 'scrollPan', deltaX: 2_000, deltaY: 1_500 },
              {
                type: 'zoom',
                x: viewport.clientWidth * 0.5,
                y: viewport.clientHeight * 0.5,
                deltaLog2: 1,
              },
            ],
          },
        });
        return {
          beforeCenter: Reflect.get(beforeInput ?? {}, 'worldCenter'),
          afterCenter: Reflect.get(inputResult ?? {}, 'worldCenter'),
          beforeZoom: Reflect.get(beforeInput ?? {}, 'log2Zoom'),
          afterZoom: Reflect.get(inputResult ?? {}, 'log2Zoom'),
          canvasPositionCommit: Reflect.get(inputResult ?? {}, 'canvasPositionCommit'),
        };
      });
      const canvasPositionCommit = Reflect.get(panResult ?? {}, 'canvasPositionCommit');
      if (canvasPositionCommit !== null && canvasPositionCommit !== undefined) {
        throw new TypeError(
          `Canvas pan/zoom rewrote packed positions: ${JSON.stringify(canvasPositionCommit)}`,
        );
      }
      const beforeCenter = Reflect.get(panResult ?? {}, 'beforeCenter');
      const afterCenter = Reflect.get(panResult ?? {}, 'afterCenter');
      const beforeZoom = Number(Reflect.get(panResult ?? {}, 'beforeZoom'));
      const afterZoom = Number(Reflect.get(panResult ?? {}, 'afterZoom'));
      if (!Array.isArray(beforeCenter) || !Array.isArray(afterCenter)) {
        throw new TypeError(`Canvas pan did not report camera centres: ${JSON.stringify(panResult)}`);
      }
      const cameraMoved =
        Math.abs(Number(beforeCenter[0]) - Number(afterCenter[0])) > 1 ||
        Math.abs(Number(beforeCenter[1]) - Number(afterCenter[1])) > 1;
      if (!cameraMoved) {
        throw new TypeError(`Canvas pan did not move the camera: ${JSON.stringify(panResult)}`);
      }
      expect(afterZoom).not.toBe(beforeZoom);

      const hitsAfterPan = await scanNativeCanvasHits();
      expect(hitsAfterPan).not.toContain(nearA);
      expect(hitsAfterPan).not.toContain(nearB);
      expect(hitsAfterPan).not.toContain(distant);

      const afterPan = await readLibraryCanvasRects();
      expect(canvasRectsClose(afterPan[nearA] ?? [], nearARect)).toBe(true);
      expect(canvasRectsClose(afterPan[nearB] ?? [], nearBRect)).toBe(true);
      expect(canvasRectsClose(afterPan[distant] ?? [], distantRect)).toBe(true);

      await revealAndPickNativeCanvasItem(nearA);
      await revealAndPickNativeCanvasItem(distant);
      const afterReveal = await readLibraryCanvasRects();
      expect(canvasRectsClose(afterReveal[nearA] ?? [], nearARect)).toBe(true);
      expect(canvasRectsClose(afterReveal[distant] ?? [], distantRect)).toBe(true);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('undoes and redoes a native Canvas group move as one history entry', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-canvas-undo-'));
    const originalA: [number, number, number, number] = [0, 0, 120, 80];
    const originalB: [number, number, number, number] = [144, 0, 120, 80];
    try {
      await writeTinyPngCorpus(scanRoot, 2);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 2) {
          throw new TypeError('Canvas undo fixture did not return two browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const nearA = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const nearB = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: nearA, rect: originalA },
        { locationKey: nearB, rect: originalB },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 2,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      await browser.execute(
        (locationKeys) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const selectLocationSet = Reflect.get(bridge ?? {}, 'selectLocationSet');
          if (typeof selectLocationSet !== 'function')
            throw new TypeError('Missing selectLocationSet bridge');
          Reflect.apply(selectLocationSet, bridge, [locationKeys]);
        },
        [nearA, nearB],
      );
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(nearA);
      const beforeMove = await readLibraryCanvasRects();
      if (!beforeMove[nearA] || !beforeMove[nearB]) {
        throw new TypeError('Canvas undo fixture did not expose starting rectangles');
      }

      const moved = await browser.tauri.execute(
        async ({ core }, payload) => {
          const viewport = document.querySelector<HTMLElement>('[data-testid="atlas-viewport"]');
          if (!viewport) throw new TypeError('Canvas viewport is unavailable');
          const startX = viewport.clientWidth * 0.5;
          const startY = viewport.clientHeight * 0.5;
          await core.invoke('viewport_apply_input', {
            batch: { events: [{ type: 'zoom', x: startX, y: startY, deltaLog2: 6 }] },
          });
          await core.invoke('viewport_reveal_item', { payload: { itemId: payload.anchorLocationKey } });
          const picked = await core.invoke('viewport_pick', { payload: { x: startX, y: startY } });
          if (Reflect.get(picked ?? {}, 'itemId') !== payload.anchorLocationKey) {
            throw new TypeError(
              `Canvas scene did not expose the revealed asset at the viewport centre (picked ${String(Reflect.get(picked ?? {}, 'itemId'))})`,
            );
          }
          const inputResult = await core.invoke('viewport_apply_input', {
            batch: {
              events: [
                { type: 'pointerDown', x: startX, y: startY },
                { type: 'pointerMove', x: startX + 80, y: startY + 40, dtMs: 16 },
                { type: 'pointerUp' },
              ],
            },
          });
          return Reflect.get(inputResult ?? {}, 'canvasPositionCommit');
        },
        { anchorLocationKey: nearA },
      );
      const movedPositions = Reflect.get(moved ?? {}, 'positions');
      const movedIds = Array.isArray(movedPositions)
        ? movedPositions.map((position) => String(Reflect.get(position ?? {}, 'itemId')))
        : [];
      if (
        Reflect.get(moved ?? {}, 'anchorItemId') !== nearA ||
        !movedIds.includes(nearA) ||
        !movedIds.includes(nearB)
      ) {
        throw new TypeError(
          `Native Canvas group move did not commit both identities: ${JSON.stringify(moved)}`,
        );
      }

      await applyCanvasNativeCommit(moved);

      await browser.waitUntil(
        async () => {
          const rects = await readLibraryCanvasRects();
          const currentA = rects[nearA];
          const currentB = rects[nearB];
          const startA = beforeMove[nearA];
          const startB = beforeMove[nearB];
          return Boolean(
            currentA &&
            currentB &&
            startA &&
            startB &&
            !canvasRectsClose(currentA, startA) &&
            !canvasRectsClose(currentB, startB),
          );
        },
        { timeout: 5_000, timeoutMsg: 'Canvas history did not record the native group move' },
      );
      const afterMove = await readLibraryCanvasRects();

      await applyCanvasHistory('undo');
      await browser.waitUntil(
        async () => {
          const rects = await readLibraryCanvasRects();
          const currentA = rects[nearA];
          const currentB = rects[nearB];
          const startA = beforeMove[nearA];
          const startB = beforeMove[nearB];
          return Boolean(
            currentA &&
            currentB &&
            startA &&
            startB &&
            canvasRectsClose(currentA, startA) &&
            canvasRectsClose(currentB, startB),
          );
        },
        { timeout: 5_000, timeoutMsg: 'Canvas undo did not restore both original rectangles' },
      );

      await applyCanvasHistory('redo');
      await browser.waitUntil(
        async () => {
          const rects = await readLibraryCanvasRects();
          const currentA = rects[nearA];
          const currentB = rects[nearB];
          const movedA = afterMove[nearA];
          const movedB = afterMove[nearB];
          return Boolean(
            currentA &&
            currentB &&
            movedA &&
            movedB &&
            canvasRectsClose(currentA, movedA) &&
            canvasRectsClose(currentB, movedB),
          );
        },
        { timeout: 5_000, timeoutMsg: 'Canvas redo did not restore the moved group' },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('rolls a failed Canvas persist back without writing the catalogue', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-canvas-persist-fail-'));
    const originalA: [number, number, number, number] = [0, 0, 120, 80];
    const originalB: [number, number, number, number] = [144, 0, 120, 80];
    try {
      await writeTinyPngCorpus(scanRoot, 2);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 8 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 2) {
          throw new TypeError('Canvas persist-fail fixture did not return two browse assets');
        }
        return { assets, rootId };
      }, scanRoot);

      const nearA = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const nearB = String(Reflect.get(scan.assets[1] ?? {}, 'locationKey'));
      const positions = [
        { locationKey: nearA, rect: originalA },
        { locationKey: nearB, rect: originalB },
      ];
      await browser.tauri.execute(
        async ({ core }, payload) => {
          await core.invoke('library_set_canvas_positions', {
            payload: { rootId: payload.rootId, positions: payload.positions },
          });
        },
        { positions, rootId: scan.rootId },
      );
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing E2E library bridge');
          const rects = new Map(payload.positions.map((position) => [position.locationKey, position.rect]));
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total: 2,
              offset: 0,
              assets: payload.assets.map((asset) => {
                const locationKey = String(Reflect.get(asset, 'locationKey'));
                const canvasRect = rects.get(locationKey);
                return canvasRect ? { ...asset, canvasRect } : asset;
              }),
              issues: [],
            },
          ]);
        },
        { assets: scan.assets, positions, rootId: scan.rootId, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      await $('[data-testid="layout-canvas"]').click();
      await expect(app).toHaveAttribute('data-layout-mode', 'canvas');
      const beforeMove = await readLibraryCanvasRects();
      const startA = beforeMove[nearA];
      const startB = beforeMove[nearB];
      if (!startA || !startB) {
        throw new TypeError('Canvas persist-fail fixture did not expose starting rectangles');
      }

      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('library_e2e_arm_canvas_persist_fail');
      });
      await applyCanvasNativeCommit({
        anchorItemId: nearA,
        positions: [
          {
            itemId: nearA,
            rect: [startA[0]! + 400, startA[1]! + 200, startA[2]!, startA[3]!],
            previousRect: startA,
          },
          {
            itemId: nearB,
            rect: [startB[0]! + 400, startB[1]! + 200, startB[2]!, startB[3]!],
            previousRect: startB,
          },
        ],
      });

      await browser.waitUntil(
        async () => {
          const rects = await readLibraryCanvasRects();
          const currentA = rects[nearA];
          const currentB = rects[nearB];
          return Boolean(
            currentA && currentB && canvasRectsClose(currentA, startA) && canvasRectsClose(currentB, startB),
          );
        },
        { timeout: 5_000, timeoutMsg: 'Failed Canvas persist did not restore the previous rectangles' },
      );

      const catalogRects = await browser.tauri.execute(
        async ({ core }, payload) => {
          const page = await core.invoke('library_browse_page', {
            rootId: payload.rootId,
            offset: 0,
            limit: 8,
          });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets)) return {};
          return Object.fromEntries(
            assets.map((asset) => [
              String(Reflect.get(asset ?? {}, 'locationKey')),
              Reflect.get(asset ?? {}, 'canvasRect'),
            ]),
          );
        },
        { rootId: scan.rootId },
      );
      const catalogA = canvasRectFromUnknown(Reflect.get(catalogRects ?? {}, nearA));
      const catalogB = canvasRectFromUnknown(Reflect.get(catalogRects ?? {}, nearB));
      if (
        !catalogA ||
        !catalogB ||
        !canvasRectsClose(catalogA, startA) ||
        !canvasRectsClose(catalogB, startB)
      ) {
        throw new TypeError(
          `Catalogue diverged after a failed Canvas persist: ${JSON.stringify(catalogRects)}`,
        );
      }
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('advances a held Grid ArrowRight past the next neighbour', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-held-arrow-'));
    try {
      await writeTinyPngCorpus(scanRoot, 24);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 24 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 24) {
          throw new TypeError('Held-arrow fixture did not return 24 browse assets');
        }
        const total = Reflect.get(page ?? {}, 'total');
        const offset = Reflect.get(page ?? {}, 'offset');
        return { assets, offset, rootId, total };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          const firstKey = String(Reflect.get(payload.assets[0] ?? {}, 'locationKey'));
          Reflect.apply(selectLocation, bridge, [firstKey]);
        },
        { ...scan, rootPath: scanRoot },
      );

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');

      await dispatchViewportHeldArrow('ArrowRight', 8);
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === 'image-00008.png',
        {
          timeout: 5_000,
          timeoutMsg: 'Held Grid ArrowRight did not advance past the immediate neighbour',
        },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('pages, homes and ends through a native Grid result', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-grid-page-'));
    const total = 80;
    const lastName = `image-${String(total - 1).padStart(5, '0')}.png`;
    try {
      await writeTinyPngCorpus(scanRoot, total);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 80 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 80) {
          throw new TypeError('Grid page fixture did not return 80 browse assets');
        }
        const pageTotal = Reflect.get(page ?? {}, 'total');
        const offset = Reflect.get(page ?? {}, 'offset');
        return { assets, offset, rootId, total: pageTotal };
      }, scanRoot);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          const firstKey = String(Reflect.get(payload.assets[0] ?? {}, 'locationKey'));
          Reflect.apply(selectLocation, bridge, [firstKey]);
        },
        { ...scan, rootPath: scanRoot },
      );

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const lastKey = String(Reflect.get(scan.assets[total - 1] ?? {}, 'locationKey'));
      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_grid_snapshot'),
          );
          return Number(Reflect.get(snapshot ?? {}, 'total')) === total;
        },
        { timeout: 10_000, timeoutMsg: 'Native Grid catalog did not expose 80 identities' },
      );
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');

      await dispatchViewportKey('PageDown');
      let pageDownName = 'image-00000.png';
      await browser.waitUntil(
        async () => {
          pageDownName = await $('[data-testid="inspector-name"]').getText();
          return pageDownName !== 'image-00000.png';
        },
        { timeout: 5_000, timeoutMsg: 'Grid PageDown did not leave the first image' },
      );
      expect(inspectorSequence(pageDownName)).toBeGreaterThan(1);

      await dispatchViewportKey('End');
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === lastName,
        {
          timeout: 5_000,
          timeoutMsg: 'Grid End did not select the last image',
        },
      );
      await waitForNativeSceneLocation(lastKey);

      await dispatchViewportKey('PageUp');
      let pageUpName = lastName;
      await browser.waitUntil(
        async () => {
          pageUpName = await $('[data-testid="inspector-name"]').getText();
          return pageUpName !== lastName;
        },
        { timeout: 5_000, timeoutMsg: 'Grid PageUp did not leave the last image' },
      );
      expect(inspectorSequence(pageUpName)).toBeLessThan(total - 2);

      await dispatchViewportKey('Home');
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === 'image-00000.png',
        {
          timeout: 5_000,
          timeoutMsg: 'Grid Home did not return to the first image',
        },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('keeps Grid density and the active anchor across thumbnail size and sidebar changes', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-grid-density-'));
    const total = 80;
    const anchorName = 'image-00020.png';
    try {
      await enableBalancedChrome();
      await writeTinyPngCorpus(scanRoot, total);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 80 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 80) {
          throw new TypeError('Grid density fixture did not return 80 browse assets');
        }
        const pageTotal = Reflect.get(page ?? {}, 'total');
        const offset = Reflect.get(page ?? {}, 'offset');
        return { assets, offset, rootId, total: pageTotal };
      }, scanRoot);

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const anchorKey = String(Reflect.get(scan.assets[20] ?? {}, 'locationKey'));
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          Reflect.apply(selectLocation, bridge, [payload.firstKey]);
        },
        { ...scan, firstKey, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await chooseViewerOption('camera-reset');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_grid_snapshot'),
          );
          return Number(Reflect.get(snapshot ?? {}, 'total')) === total;
        },
        { timeout: 10_000, timeoutMsg: 'Native Grid catalog did not expose 80 identities' },
      );

      await browser.execute((locationKey) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
        if (typeof selectLocation !== 'function') throw new TypeError('Missing selectLocation bridge');
        Reflect.apply(selectLocation, bridge, [locationKey]);
      }, anchorKey);
      await browser.tauri.execute(async ({ core }, itemId) => {
        await core.invoke('viewport_reveal_item', { payload: { itemId } });
      }, anchorKey);
      await waitForNativeSceneLocation(anchorKey);
      await expect($('[data-testid="inspector-name"]')).toHaveText(anchorName);
      await expect($('[data-testid="zoom-in"]')).toHaveAttribute('aria-label', 'Agrandir les vignettes');
      await expect($('[data-testid="thumbnail-size-value"]')).toHaveText('×1.0');
      await expect($('[data-testid="atlas-sidebar"]')).toBeDisplayed();

      const before = await readNativeGridDensityProbe(anchorKey);
      expect(before.anchorVisible).toBe(true);
      expect(before.targetHeight).toBe(164);
      expect(before.rowItemCount).toBeGreaterThan(1);

      let densityLabel = '×1.0';
      await $('[data-testid="zoom-in"]').click();
      await browser.waitUntil(
        async () => {
          densityLabel = await $('[data-testid="thumbnail-size-value"]').getText();
          return densityLabel !== '×1.0';
        },
        { timeout: 5_000, timeoutMsg: 'Grid thumbnail size control did not leave ×1.0' },
      );
      const afterFirstZoomLabel = densityLabel;
      await $('[data-testid="zoom-in"]').click();
      await browser.waitUntil(
        async () => {
          densityLabel = await $('[data-testid="thumbnail-size-value"]').getText();
          return densityLabel !== afterFirstZoomLabel;
        },
        { timeout: 5_000, timeoutMsg: 'Grid thumbnail size control did not advance a second step' },
      );
      expect(densityLabel).not.toBe('×1.0');

      let afterDensity = before;
      await browser.waitUntil(
        async () => {
          afterDensity = await readNativeGridDensityProbe(anchorKey);
          return afterDensity.targetHeight > before.targetHeight + 1 && afterDensity.anchorVisible;
        },
        { timeout: 5_000, timeoutMsg: 'Native Grid density did not increase with the thumbnail control' },
      );
      await expect($('[data-testid="inspector-name"]')).toHaveText(anchorName);
      await waitForNativeSceneLocation(anchorKey);
      expect(afterDensity.rowItemCount).toBeLessThan(before.rowItemCount);
      expect(afterDensity.viewportWidth).toBe(before.viewportWidth);

      await $('[data-testid="sidebar-toggle"]').click();
      await browser.waitUntil(
        async () => (await $('[data-testid="atlas-sidebar"]').getAttribute('aria-hidden')) === 'true',
        { timeout: 5_000, timeoutMsg: 'Sidebar toggle did not hide the library sidebar' },
      );

      let afterSidebar = afterDensity;
      await browser.waitUntil(
        async () => {
          afterSidebar = await readNativeGridDensityProbe(anchorKey);
          return (
            afterSidebar.viewportWidth > afterDensity.viewportWidth + 80 &&
            afterSidebar.anchorVisible &&
            Math.abs(afterSidebar.targetHeight - afterDensity.targetHeight) < 0.5
          );
        },
        {
          timeout: 5_000,
          timeoutMsg: 'Hiding the sidebar did not widen the native Grid while keeping density',
        },
      );
      await expect($('[data-testid="thumbnail-size-value"]')).toHaveText(densityLabel);
      await expect($('[data-testid="inspector-name"]')).toHaveText(anchorName);
      await waitForNativeSceneLocation(anchorKey);
      expect(afterSidebar.rowItemCount).toBeGreaterThan(afterDensity.rowItemCount);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('moves Grid ArrowUp and ArrowDown by row instead of the next neighbour', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-grid-row-arrow-'));
    const total = 80;
    try {
      await writeTinyPngCorpus(scanRoot, total);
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
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 80 });
        const assets = Reflect.get(page ?? {}, 'assets');
        if (!Array.isArray(assets) || assets.length !== 80) {
          throw new TypeError('Grid row-arrow fixture did not return 80 browse assets');
        }
        const pageTotal = Reflect.get(page ?? {}, 'total');
        const offset = Reflect.get(page ?? {}, 'offset');
        return { assets, offset, rootId, total: pageTotal };
      }, scanRoot);

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          Reflect.apply(selectLocation, bridge, [payload.firstKey]);
        },
        { ...scan, firstKey, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_grid_snapshot'),
          );
          return Number(Reflect.get(snapshot ?? {}, 'total')) === total;
        },
        { timeout: 10_000, timeoutMsg: 'Native Grid catalog did not expose 80 identities' },
      );
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');

      await dispatchViewportKey('ArrowRight', 2);
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === 'image-00002.png',
        { timeout: 5_000, timeoutMsg: 'Grid ArrowRight did not reach the third thumbnail of the first row' },
      );
      const columnName = 'image-00002.png';
      const columnSequence = inspectorSequence(columnName);

      await dispatchViewportKey('ArrowDown');
      let downName = columnName;
      await browser.waitUntil(
        async () => {
          downName = await $('[data-testid="inspector-name"]').getText();
          return downName !== columnName;
        },
        { timeout: 5_000, timeoutMsg: 'Grid ArrowDown did not leave the current row' },
      );
      expect(inspectorSequence(downName)).toBeGreaterThan(columnSequence + 1);

      await dispatchViewportKey('ArrowDown');
      let fartherName = downName;
      await browser.waitUntil(
        async () => {
          fartherName = await $('[data-testid="inspector-name"]').getText();
          return fartherName !== downName;
        },
        { timeout: 5_000, timeoutMsg: 'Grid ArrowDown did not reach a second neighbouring row' },
      );
      expect(inspectorSequence(fartherName)).toBeGreaterThan(inspectorSequence(downName));

      await dispatchViewportKey('ArrowUp');
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === downName,
        { timeout: 5_000, timeoutMsg: 'Grid ArrowUp did not reverse to the previous row' },
      );
      await dispatchViewportKey('ArrowUp');
      await browser.waitUntil(
        async () => (await $('[data-testid="inspector-name"]').getText()) === columnName,
        { timeout: 5_000, timeoutMsg: 'Grid ArrowUp did not restore the intended column' },
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('selects the complete native Grid result with Cmd+A including keys outside the resident page', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-select-all-'));
    const total = 80;
    const residentLimit = 24;
    try {
      await writeTinyPngCorpus(scanRoot, total);
      const scan = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const rootId = Reflect.get(result ?? {}, 'rootId');
          if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
          const page = await core.invoke('library_browse_page', {
            rootId,
            offset: 0,
            limit: payload.residentLimit,
          });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets) || assets.length !== payload.residentLimit) {
            throw new TypeError('Select-all fixture did not return a bounded resident page');
          }
          const pageTotal = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          return { assets, offset, rootId, total: pageTotal };
        },
        { path: scanRoot, residentLimit },
      );

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const residentKeys = browseLocationKeys(scan);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          Reflect.apply(selectLocation, bridge, [payload.firstKey]);
        },
        { ...scan, firstKey, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      let lastKey = '';
      await browser.waitUntil(
        async () => {
          const snapshot = await browser.tauri.execute(async ({ core }) =>
            core.invoke('viewport_grid_snapshot'),
          );
          const items = Reflect.get(snapshot ?? {}, 'items');
          if (!Array.isArray(items) || Number(Reflect.get(snapshot ?? {}, 'total')) !== total) return false;
          const keys = items.flatMap((item) => {
            const key = Reflect.get(item ?? {}, 'locationKey');
            return typeof key === 'string' ? [key] : [];
          });
          if (!keys.includes(firstKey)) return false;
          const key = keys.at(-1);
          if (!key) return false;
          lastKey = key;
          return true;
        },
        { timeout: 10_000, timeoutMsg: 'Native Grid catalog did not expose 80 identities' },
      );
      expect(residentKeys).toHaveLength(residentLimit);
      expect(residentKeys.includes(lastKey)).toBe(false);
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00000.png');
      await expect($('[data-testid="library-total"]')).toHaveText(String(total));

      await dispatchViewportKey('ArrowRight', 1, true);
      await browser.waitUntil(
        async () => (await readSmokeLibrarySelection()).selectedLocationKeys.length === 2,
        { timeout: 5_000, timeoutMsg: 'Shift+ArrowRight did not extend the Grid selection by one neighbour' },
      );
      const ranged = await readSmokeLibrarySelection();
      expect(ranged.selectedLocationKey).not.toBe(firstKey);
      expect(ranged.selectedLocationKeys).toHaveLength(2);

      await browser.waitUntil(
        async () => {
          await dispatchViewportSelectAll();
          const selected = await readSmokeLibrarySelection();
          return (
            selected.selectedLocationKeys.length === total && selected.selectedLocationKeys.includes(lastKey)
          );
        },
        { timeout: 10_000, timeoutMsg: 'Cmd+A did not select identities outside the resident browse page' },
      );
      const selected = await readSmokeLibrarySelection();
      expect(selected.selectedLocationKey).toBe(ranged.selectedLocationKey);
      expect(selected.selectedLocationKeys).toHaveLength(total);
      await expect($('[data-testid="inspector-name"]')).toHaveText('image-00001.png');
      await expect($('[data-testid="layout-compare"]')).toBeDisabled();
      await expect($('[data-testid="layout-compare"]')).toHaveAttribute(
        'aria-label',
        `Comparer — ${total.toLocaleString('fr-FR')} images sélectionnées, maximum 6`,
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('classifies a complete Cmd+A Grid selection then limits a later Cmd+A to the filtered result', async function () {
    this.timeout(60_000);
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-select-all-classify-'));
    const total = 80;
    const residentLimit = 24;
    const favoriteNames = ['image-00000.png', 'image-00001.png', 'image-00025.png', 'image-00079.png'];
    const outsideName = 'image-00040.png';
    try {
      await writeTinyPngCorpus(scanRoot, total);
      const scan = await browser.tauri.execute(
        async ({ core }, payload) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transformCallback !== 'function')
            throw new TypeError('Tauri callback API is unavailable');
          const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
          if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
          const folderGrantId = await core.invoke('library_e2e_grant_folder', { path: payload.path });
          const result = await core.invoke('library_scan_folder', {
            folderGrantId,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${callbackId}`,
          });
          const rootId = Reflect.get(result ?? {}, 'rootId');
          if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
          const fullPage = await core.invoke('library_browse_page', {
            rootId,
            offset: 0,
            limit: payload.total,
          });
          const fullAssets = Reflect.get(fullPage ?? {}, 'assets');
          if (!Array.isArray(fullAssets) || fullAssets.length !== payload.total) {
            throw new TypeError('Classification fixture did not return the complete catalogue');
          }
          const favoriteNameSet = new Set(payload.favoriteNames);
          const favorites = fullAssets.flatMap((asset) => {
            const fileName = String(Reflect.get(asset ?? {}, 'fileName'));
            const assetId = Reflect.get(asset ?? {}, 'assetId');
            const locationKey = Reflect.get(asset ?? {}, 'locationKey');
            if (
              !favoriteNameSet.has(fileName) ||
              typeof assetId !== 'string' ||
              typeof locationKey !== 'string'
            ) {
              return [];
            }
            return [{ assetId, locationKey, fileName, rating: 0, favorite: true, label: null }];
          });
          if (favorites.length !== payload.favoriteNames.length) {
            throw new TypeError('Classification fixture did not resolve the off-page favorites');
          }
          await core.invoke('library_update_classifications', {
            payload: {
              assets: favorites.map((asset) => ({
                assetId: asset.assetId,
                rating: asset.rating,
                favorite: asset.favorite,
                label: asset.label,
              })),
            },
          });
          const page = await core.invoke('library_browse_page', {
            rootId,
            offset: 0,
            limit: payload.residentLimit,
          });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets) || assets.length !== payload.residentLimit) {
            throw new TypeError('Select-all fixture did not return a bounded resident page');
          }
          const outside = fullAssets.find(
            (asset) => String(Reflect.get(asset ?? {}, 'fileName')) === payload.outsideName,
          );
          const outsideKey = Reflect.get(outside ?? {}, 'locationKey');
          const lastFavorite = favorites.find((asset) => asset.fileName === 'image-00079.png');
          if (typeof outsideKey !== 'string' || !lastFavorite) {
            throw new TypeError('Classification fixture lost the off-page identities');
          }
          return {
            assets,
            offset: Reflect.get(page ?? {}, 'offset'),
            rootId,
            total: Reflect.get(page ?? {}, 'total'),
            outsideKey,
            lastFavoriteKey: lastFavorite.locationKey,
            favoriteKeys: favorites.map((asset) => asset.locationKey),
          };
        },
        { path: scanRoot, total, residentLimit, favoriteNames, outsideName },
      );

      const firstKey = String(Reflect.get(scan.assets[0] ?? {}, 'locationKey'));
      const residentKeys = browseLocationKeys(scan);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
          const selectLocation = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof hydrateLibrary !== 'function' || typeof selectLocation !== 'function') {
            throw new TypeError('Missing E2E library bridge');
          }
          Reflect.apply(hydrateLibrary, bridge, [{ ...payload, issues: [], rootPath: payload.rootPath }]);
          Reflect.apply(selectLocation, bridge, [payload.firstKey]);
        },
        { ...scan, firstKey, rootPath: scanRoot },
      );

      const app = $('[data-testid="atlas-app"]');
      if ((await app.getAttribute('data-layout-mode')) !== 'grid') {
        await $('[data-testid="layout-grid"]').click();
      }
      await expect(app).toHaveAttribute('data-layout-mode', 'grid');
      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_reset_camera');
      });
      await waitForNativeSceneLocation(firstKey);
      const lastKey = await waitForNativeGridIdentityCount(total);
      expect(residentKeys).toHaveLength(residentLimit);
      expect(residentKeys.includes(lastKey)).toBe(false);
      expect(residentKeys.includes(scan.lastFavoriteKey)).toBe(false);
      expect(residentKeys.includes(scan.outsideKey)).toBe(false);
      await expect($('[data-testid="library-total"]')).toHaveText(String(total));

      await browser.waitUntil(
        async () => {
          await dispatchViewportSelectAll();
          const selected = await readSmokeLibrarySelection();
          return (
            selected.selectedLocationKeys.length === total && selected.selectedLocationKeys.includes(lastKey)
          );
        },
        { timeout: 10_000, timeoutMsg: 'Cmd+A did not select identities outside the resident browse page' },
      );

      await $('[data-testid="inspector-rating-3"]').click();
      await browser.waitUntil(
        async () => {
          const page = await browser.tauri.execute(
            async ({ core }, rootId) => core.invoke('library_browse_page', { rootId, offset: 0, limit: 80 }),
            scan.rootId,
          );
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets) || assets.length !== total) return false;
          const byName = new Map(
            assets.map((asset) => [String(Reflect.get(asset ?? {}, 'fileName')), asset]),
          );
          const lastFavorite = byName.get('image-00079.png');
          const outside = byName.get(outsideName);
          return (
            Number(Reflect.get(lastFavorite ?? {}, 'rating')) === 3 &&
            Boolean(Reflect.get(lastFavorite ?? {}, 'favorite')) &&
            Number(Reflect.get(outside ?? {}, 'rating')) === 3 &&
            !Reflect.get(outside ?? {}, 'favorite')
          );
        },
        {
          timeout: 10_000,
          timeoutMsg: 'Rating 3 did not persist for the complete Cmd+A selection including off-page keys',
        },
      );

      await expandBrowseFilters();
      await $('[data-testid="filter-favorite"]').click();
      await expect($('[data-testid="library-total"]')).toHaveText(String(favoriteNames.length));
      const filteredLastKey = await waitForNativeGridIdentityCount(favoriteNames.length);
      expect(filteredLastKey).toBe(scan.lastFavoriteKey);

      await browser.waitUntil(
        async () => {
          await dispatchViewportSelectAll();
          const selected = await readSmokeLibrarySelection();
          return (
            selected.selectedLocationKeys.length === favoriteNames.length &&
            selected.selectedLocationKeys.includes(scan.lastFavoriteKey) &&
            !selected.selectedLocationKeys.includes(scan.outsideKey)
          );
        },
        { timeout: 10_000, timeoutMsg: 'Cmd+A did not stay limited to the filtered favorite result' },
      );
      const filteredSelection = await readSmokeLibrarySelection();
      expect(filteredSelection.selectedLocationKeys).toHaveLength(favoriteNames.length);
      expect(new Set(filteredSelection.selectedLocationKeys)).toEqual(new Set(scan.favoriteKeys));
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('routes dropped folder batches through source admission and reports unsupported files', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-drop-'));
    try {
      await writeTinyPngCorpus(scanRoot, 1);
      const nestedFolder = join(scanRoot, 'nested');
      const looseFile = join(scanRoot, 'loose.txt');
      await mkdir(nestedFolder);
      await writeFile(looseFile, 'not an image');

      const dropTarget = $('[data-testid="atlas-viewport"]');
      await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_e2e_set_drop_hover', { hovering: true }),
      );
      await expect(dropTarget).toHaveAttribute('data-drop-hover', 'true');
      await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_e2e_set_drop_hover', { hovering: false }),
      );
      await expect(dropTarget).toHaveAttribute('data-drop-hover', 'false');

      const diagnosticToggle = $('[data-testid="diagnostic-console-toggle"]');
      await diagnosticToggle.click();
      const diagnosticClear = $('[data-testid="diagnostic-console-clear"]');
      await diagnosticClear.waitForDisplayed();
      await diagnosticClear.click();
      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [looseFile],
      );
      await expect($('[data-testid="diagnostic-console-log"]')).toHaveText(
        expect.stringContaining('Déposez un dossier, pas des fichiers isolés.'),
      );

      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [scanRoot, nestedFolder],
      );
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await $('[data-testid="diagnostic-console-close"]').click();
      await expect($('[data-testid="atlas-diagnostic-console"]')).not.toExist();

      await browser.tauri.execute(
        async ({ core }, paths) => core.invoke('library_e2e_drop_paths', { paths }),
        [scanRoot],
      );
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      expect(await $('body').getText()).not.toContain(scanRoot);
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('recovers an interrupted native rename through the desktop startup recovery path', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-rename-restart-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await Promise.all([
        writeFile(join(scanRoot, 'before-a.png'), png),
        writeFile(join(scanRoot, 'before-b.png'), png),
      ]);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const assets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(assets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      await openNativeRenameFromSelection(browseLocationKeys(scan.page));
      await $('[data-testid="rename-template"]').setValue('restarted-{seq:00}.{ext}');
      await $('[data-testid="rename-preview"]').click();
      await expect($$('[data-testid="rename-preview-row"]')).toBeElementsArrayOfSize(2);
      await browser.tauri.execute(async ({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await $('[data-testid="rename-error"]').waitForDisplayed({ timeout: 15_000 });
      expect((await readdir(scanRoot)).toSorted()).toEqual(['before-a.png', 'before-b.png']);

      const recovery = await browser.tauri.execute(async ({ core }) =>
        core.invoke('rename_e2e_run_startup_recovery'),
      );
      expect(Number(Reflect.get(recovery ?? {}, 'recovered'))).toBeGreaterThanOrEqual(1);
      expect((await readdir(scanRoot)).toSorted()).toEqual(['restarted-01.png', 'restarted-02.png']);

      const recovered = await browser.tauri.execute(
        async ({ core }, rootId) => core.invoke('rename_operations_list', { payload: { rootId, limit: 25 } }),
        scan.rootId,
      );
      const operations = Reflect.get(recovered ?? {}, 'operations');
      expect(Array.isArray(operations)).toBe(true);
      if (!Array.isArray(operations)) throw new TypeError('Rename history is unavailable after restart');
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).toContain(
        'undo',
      );
      expect(operations.map((operation) => Reflect.get(operation ?? {}, 'availableAction'))).not.toContain(
        'resume',
      );
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });

  it('persists an inspector Unicode note through native catalogue IPC', async () => {
    const scanRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-note-'));
    try {
      const png = Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
        'base64',
      );
      await writeFile(join(scanRoot, 'horizon.png'), png);
      const scan = await browser.tauri.execute(async ({ core }, path) => {
        const scanId = crypto.randomUUID();
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
        const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
        if (!Number.isInteger(callbackId)) throw new TypeError('Tauri callback identifier is invalid');
        const folderGrantId = await core.invoke('library_e2e_grant_folder', { path });
        const result = await core.invoke('library_scan_folder', {
          folderGrantId,
          scanId,
          onProgress: `__CHANNEL__:${callbackId}`,
        });
        const rootId = Reflect.get(result ?? {}, 'rootId');
        if (typeof rootId !== 'string') throw new TypeError('Scan did not return a root identifier');
        const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 10 });
        return { page, rootId };
      }, scanRoot);
      const assets = Reflect.get(scan.page ?? {}, 'assets');
      if (!Array.isArray(assets) || assets.length === 0) throw new TypeError('Scan did not return assets');
      const assetId = String(Reflect.get(assets[0] ?? {}, 'assetId'));
      const note = 'Café d’été 日本語';
      const written = await browser.tauri.execute(
        async ({ core }, payload) => core.invoke('library_set_asset_note', { payload }),
        { assetId, note },
      );
      expect(Reflect.get(written ?? {}, 'note')).toBe(note);
      const stored = await browser.tauri.execute(
        async ({ core }, id) => core.invoke('library_read_asset_note', { assetId: id }),
        assetId,
      );
      expect(Reflect.get(stored ?? {}, 'note')).toBe(note);

      await browser.execute(
        (payload) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          if (!bridge || typeof bridge !== 'object') throw new TypeError('Missing E2E bridge');
          const hydrateLibrary = Reflect.get(bridge, 'hydrateLibrary');
          if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
          const page = payload.page;
          const pageAssets = Reflect.get(page ?? {}, 'assets');
          const total = Reflect.get(page ?? {}, 'total');
          const offset = Reflect.get(page ?? {}, 'offset');
          if (!Array.isArray(pageAssets) || typeof total !== 'number' || typeof offset !== 'number') {
            throw new TypeError('Native browse page is malformed');
          }
          Reflect.apply(hydrateLibrary, bridge, [
            {
              rootId: payload.rootId,
              rootPath: payload.rootPath,
              total,
              offset,
              assets: pageAssets,
              issues: [],
            },
          ]);
        },
        { page: scan.page, rootId: scan.rootId, rootPath: scanRoot },
      );

      const field = $('[data-testid="inspector-note"]');
      await expect(field).toBeDisplayed();
      await field.waitUntil(async () => (await field.getValue()) === note, {
        timeout: 5_000,
        timeoutMsg: 'inspector did not load the persisted Unicode note',
      });
      await expect($('[data-testid="inspector-note-error"]')).not.toExist();
    } finally {
      await rm(scanRoot, { recursive: true, force: true });
    }
  });
});
