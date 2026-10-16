import { expect } from '@wdio/globals';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { Schema } from 'effect';
import { SourceQueryResumeSchema } from '@infinite-viewer/contracts';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { expandBrowseFilters } from '../../viewer-ui-support';

const phase = process.env['INFINITE_VIEWER_RESTART_PHASE'];
const interleaving = process.env['INFINITE_VIEWER_RESUME_INTERLEAVING'];
if (interleaving !== undefined && interleaving !== 'watch-refresh')
  throw new Error('Unsupported source resume interleaving diagnostic');
const SOURCE_QUERY_RESUME_KEY = 'infinite-viewer.source-query-resume.v1';
const directory = process.env['INFINITE_VIEWER_RESTART_LIBRARY'];
const statePath = process.env['INFINITE_VIEWER_RESTART_STATE'];
if ((phase !== 'seed' && phase !== 'verify') || !directory || !statePath)
  throw new Error('Source restart requires a phase and isolated fixture/profile');
const decodeState = Schema.decodeUnknownSync(
  Schema.Struct({
    processId: Schema.Number.pipe(Schema.int(), Schema.positive()),
    bookmark: SourceQueryResumeSchema,
    sourceIds: Schema.Array(Schema.UUID),
  }),
);
async function bookmark() {
  const raw = await browser.execute((key) => localStorage.getItem(key), SOURCE_QUERY_RESUME_KEY);
  if (!raw) throw new Error('Aggregate signet was not persisted');
  return Schema.decodeUnknownSync(SourceQueryResumeSchema)(JSON.parse(raw));
}
async function view() {
  return decodeSourceQueryView(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const context = Reflect.get(bridge ?? {}, 'getSourceQueryContext');
      const rows = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      if (typeof context !== 'function' || typeof rows !== 'function')
        throw new Error('Missing query bridge');
      return { query: Reflect.apply(context, bridge, []), assets: Reflect.apply(rows, bridge, []) };
    }),
  );
}
async function processId(): Promise<number> {
  return Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
}

async function barrierStage() {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getSourceQueryResumeBarrier');
    if (typeof read !== 'function') throw new Error('Missing resume response barrier');
    const state = Reflect.apply(read, bridge, []);
    if (typeof state !== 'object' || state === null) throw new Error('Invalid resume response barrier');
    const stage = Reflect.get(state, 'stage');
    if (typeof stage !== 'string') throw new Error('Invalid resume response barrier stage');
    return stage;
  });
}
async function rescanWhileResumeIsHeld(rootId: string) {
  await browser.waitUntil(async () => (await barrierStage()) === 'waiting');
  const previousSequence = await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getSourceQueryResumeTrace');
    if (typeof read !== 'function') throw new Error('Missing source resume trace');
    const trace = Reflect.apply(read, bridge, []);
    if (!Array.isArray(trace)) throw new Error('Invalid source resume trace');
    return Number(Reflect.get(trace.at(-1) ?? {}, 'sequence') ?? 0);
  });
  await browser.tauri.execute(
    ({ core }, id) => core.invoke('library_e2e_inject_watch_overflow', { rootId: id }),
    rootId,
  );
  await browser.waitUntil(() =>
    browser.execute((after) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getSourceQueryResumeTrace');
      if (typeof read !== 'function') throw new Error('Missing source resume trace');
      const trace = Reflect.apply(read, bridge, []);
      return (
        Array.isArray(trace) &&
        trace.some((entry) => {
          const sequence = Reflect.get(entry ?? {}, 'sequence');
          return (
            typeof sequence === 'number' &&
            sequence > after &&
            Reflect.get(entry ?? {}, 'event') === 'refresh:complete'
          );
        })
      );
    }, previousSequence),
  );
  expect(await barrierStage()).toBe('waiting');
  expect(
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const release = Reflect.get(bridge ?? {}, 'releaseSourceQueryResumeBarrier');
      if (typeof release !== 'function') throw new Error('Missing source resume release');
      return Reflect.apply(release, bridge, []);
    }),
  ).toBe(true);
}

describe(`multi-source restart (${phase})`, () => {
  afterEach(async function () {
    try {
      const diagnostic = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getSourceQueryResumeTrace');
        if (typeof read !== 'function') throw new Error('Missing source restart diagnostic');
        const barrier = Reflect.get(bridge ?? {}, 'getSourceQueryResumeBarrier');
        if (typeof barrier !== 'function') throw new Error('Missing source restart barrier diagnostic');
        return { trace: Reflect.apply(read, bridge, []), barrier: Reflect.apply(barrier, bridge, []) };
      });
      const output = resolve('artifacts', 'desktop');
      await mkdir(output, { recursive: true });
      await writeFile(
        join(output, `source-query-resume-${phase}.json`),
        JSON.stringify(
          {
            diagnostic: '[DEBUG-iv-source-resume]',
            phase,
            interleaving: interleaving ?? null,
            ...diagnostic,
          },
          null,
          2,
        ),
      );
    } catch (cause: unknown) {
      // Preserve the original restart failure if the diagnostic channel is also unavailable.
      if (this.currentTest?.state !== 'failed') throw cause;
      console.warn('[DEBUG-iv-source-resume] Diagnostic capture unavailable');
    }
  });
  if (phase === 'seed') {
    it('persists the actual off-page Photo and its query view before the process exits', async function () {
      this.timeout(120_000);
      const paths = ['first', 'second'].map((name) => join(directory, name));
      const pixels = await readFile(join(directory, 'restart.png'));
      await Promise.all(paths.map((path) => mkdir(path)));
      await Promise.all(
        Array.from({ length: 600 }, (_, index) =>
          writeFile(join(paths[index % 2]!, `image${String(index).padStart(4, '0')}.png`), pixels),
        ),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const grant = await browser.tauri.execute(
        ({ core }, folders) => core.invoke('library_e2e_grant_folders', { paths: folders }),
        paths,
      );
      await browser.execute((token) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing picker control');
        Reflect.apply(choose, bridge, [token]);
      }, grant);
      await $('[data-testid="library-add-folder"]').click();
      await $('[data-testid="library-all-sources"]').waitForEnabled();
      await $('[data-testid="library-all-sources"]').click();
      await browser.waitUntil(async () => (await view()).assets.length > 0);
      const initial = await view();
      await browser.tauri.execute(async ({ core }, roots) => {
        const pages = await Promise.all(
          roots.map((rootId: string) =>
            core.invoke('library_browse_page', { rootId, offset: 0, limit: 5000 }),
          ),
        );
        const assets = pages.flatMap((page) => {
          const rows = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(rows)) throw new Error('Missing source metadata');
          return rows.map((row) => ({
            assetId: Reflect.get(row ?? {}, 'assetId'),
            rating: 2,
            favorite: false,
            label: 'yellow',
          }));
        });
        await core.invoke('library_update_classifications', { payload: { assets } });
      }, initial.query.sourceIds);
      await expandBrowseFilters();
      await $('[data-testid="filter-rating-2"]').click();
      await $('[data-testid="browse-sort-name"]').click();
      await browser.waitUntil(async () => {
        const current = await bookmark();
        return current.filter.minimumRating === 2 && current.sort.direction === 'desc';
      });
      await browser.execute(async () => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const navigate = Reflect.get(bridge ?? {}, 'navigateSourceQueryTo');
        if (typeof navigate !== 'function') throw new Error('Missing global navigation control');
        await Reflect.apply(navigate, bridge, [599]);
      });
      await browser.waitUntil(() =>
        browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const read = Reflect.get(bridge ?? {}, 'getSourceQueryOrderLength');
          return typeof read === 'function' && Reflect.apply(read, bridge, []) === 600;
        }),
      );
      const selectedIds = await browser.tauri.execute(
        async ({ core }, saved) => {
          const page = await core.invoke('library_browse_source_query', {
            payload: {
              queryId: saved.queryId,
              expectedRevision: saved.revision,
              filter: saved.filter,
              sort: saved.sort,
              offset: 0,
              limit: 5000,
            },
          });
          const items = Reflect.get(page ?? {}, 'items');
          if (!Array.isArray(items) || items.length !== 600)
            throw new Error('Missing full restart selection');
          return items.map((item) => String(Reflect.get(item ?? {}, 'itemId')));
        },
        { ...(await bookmark()), revision: (await view()).query.revision },
      );
      await browser.execute(
        ({ ids, active }) => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const set = Reflect.get(bridge ?? {}, 'selectLocationSet');
          const select = Reflect.get(bridge ?? {}, 'selectLocation');
          if (typeof set !== 'function' || typeof select !== 'function')
            throw new Error('Missing multi-selection controls');
          Reflect.apply(set, bridge, [ids]);
          Reflect.apply(select, bridge, [active, 'activate']);
        },
        { ids: selectedIds, active: (await bookmark()).activeItemId },
      );
      await $('[data-testid="layout-focus"]').click();
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await browser.waitUntil(async () => {
        const current = await bookmark();
        return current.layout === 'focus' && current.activeIndex === 599;
      });
      const current = await bookmark();
      expect(current.activeIndex).toBeGreaterThan(512);
      expect(current.selectedItemIds).toEqual(selectedIds);
      expect(current.selectionAnchorItemId).toBe(selectedIds[0]);
      await writeFile(
        statePath,
        JSON.stringify({
          processId: await processId(),
          bookmark: current,
          sourceIds: initial.query.sourceIds,
        }),
      );
      if (interleaving === 'watch-refresh') {
        await browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const arm = Reflect.get(bridge ?? {}, 'armSourceQueryResumeBarrier');
          if (typeof arm !== 'function') throw new Error('Missing source resume response barrier');
          Reflect.apply(arm, bridge, []);
        });
        expect(await barrierStage()).toBe('armed');
      }
    });
  } else {
    it('restores query identity, sort, filter, source watches and off-page Photo in a new native process', async function () {
      this.timeout(120_000);
      const state = decodeState(JSON.parse(await readFile(statePath, 'utf8')));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const pid = await processId();
      expect(pid).not.toBe(state.processId);
      if (interleaving === 'watch-refresh') await rescanWhileResumeIsHeld(state.sourceIds[0]!);
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await browser.waitUntil(async () => (await bookmark()).activeItemId === state.bookmark.activeItemId);
      expect(await bookmark()).toMatchObject({
        queryId: state.bookmark.queryId,
        filter: state.bookmark.filter,
        sort: state.bookmark.sort,
        activeItemId: state.bookmark.activeItemId,
        activeIndex: 599,
        layout: 'focus',
      });
      const selected = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getSelection');
        if (typeof read !== 'function') throw new Error('Missing restored selection');
        return Reflect.apply(read, bridge, []);
      });
      expect(Reflect.get(selected ?? {}, 'selectedLocationKeys')).toEqual(state.bookmark.selectedItemIds);
      expect((await bookmark()).selectionAnchorItemId).toBe(state.bookmark.selectionAnchorItemId);
      const restored = await view();
      expect(restored.query.queryId).toBe(state.bookmark.queryId);
      expect(restored.query.sourceIds).toEqual(state.sourceIds);
      expect(
        restored.assets.find((asset) => asset.displayItemId === state.bookmark.activeItemId),
      ).toMatchObject({ layoutIndex: 599, fileName: 'image0000.png', rating: 2, label: 'yellow' });
      const watches = await browser.tauri.execute(({ core }) => core.invoke('library_e2e_watched_sources'));
      expect(watches).toEqual(expect.arrayContaining(state.sourceIds.map((id) => [id, expect.any(String)])));
      await browser.waitUntil(() =>
        browser.tauri.execute(async ({ core }, id) => {
          const snapshot = await core.invoke('viewport_visibility_snapshot');
          const visible = Reflect.get(snapshot ?? {}, 'visibleItemIds');
          return Array.isArray(visible) && visible.includes(id);
        }, state.bookmark.activeItemId),
      );
      await browser.waitUntil(() =>
        browser.tauri.execute(async ({ core }) => {
          const snapshot = await core.invoke('viewport_benchmark_snapshot');
          return Reflect.get(snapshot ?? {}, 'instanceCount') === 1;
        }),
      );
      await writeFile(join(directory, 'first', 'added.png'), await readFile(join(directory, 'restart.png')));
      await browser.waitUntil(() =>
        browser.tauri.execute(async ({ core }, rootId) => {
          const snapshot = await core.invoke('library_e2e_source_watch_snapshot', { rootId });
          return (
            Reflect.get(snapshot ?? {}, 'catalogTotal') === 301 &&
            Reflect.get(snapshot ?? {}, 'error') === null
          );
        }, state.sourceIds[0]),
      );
      await browser.waitUntil(async () => (await view()).query.revision > restored.query.revision);
      expect((await bookmark()).activeItemId).toBe(state.bookmark.activeItemId);
      expect((await bookmark()).selectedItemIds).toEqual(state.bookmark.selectedItemIds);
      expect((await bookmark()).selectionAnchorItemId).toBe(state.bookmark.selectionAnchorItemId);
      await $('[data-testid="photo-return"]').click();
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
      await writeFile(statePath, JSON.stringify({ ...state, processId: pid }));
    });
  }
});
