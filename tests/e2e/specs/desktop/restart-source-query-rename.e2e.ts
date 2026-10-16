import { expect } from '@wdio/globals';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { Schema } from 'effect';
import {
  SOURCE_QUERY_RENAME_COMMANDS,
  SourceQueryRenameOperationsPageSchema,
  SourceQueryResumeSchema,
} from '@infinite-viewer/contracts';
import { decodeSourceQueryView } from '../../source-query-view-support';
import { showBalancedChrome } from '../../viewer-ui-support';

const phase = process.env['INFINITE_VIEWER_RESTART_PHASE'];
const directory = process.env['INFINITE_VIEWER_RESTART_LIBRARY'];
const statePath = process.env['INFINITE_VIEWER_RESTART_STATE'];
const bookmarkKey = 'infinite-viewer.source-query-resume.v1';
if ((phase !== 'seed' && phase !== 'verify') || !directory || !statePath)
  throw new Error('Rename restart requires a phase and isolated fixture/profile');
const fixtureDirectory = directory;
const paths = ['first', 'second'].map((name) => join(directory, name));
const decodeState = Schema.decodeUnknownSync(
  Schema.Struct({
    processId: Schema.Number.pipe(Schema.int(), Schema.positive()),
    bookmark: SourceQueryResumeSchema,
    sourceIds: Schema.Array(Schema.UUID).pipe(Schema.itemsCount(2)),
    completedOperationId: Schema.UUID,
    interruptedOperationId: Schema.UUID,
    completedNames: Schema.Array(Schema.String).pipe(Schema.itemsCount(2)),
  }),
);

async function processId(): Promise<number> {
  return Number(await browser.tauri.execute(({ core }) => core.invoke('app_e2e_process_id')));
}

async function bookmark() {
  const raw = await browser.execute((key) => localStorage.getItem(key), bookmarkKey);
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

async function history(queryId: string) {
  return Schema.decodeUnknownSync(SourceQueryRenameOperationsPageSchema)(
    await browser.tauri.execute(
      ({ core }, payload) =>
        core.invoke(payload.command, { payload: { queryId: payload.queryId, limit: 10 } }),
      { command: SOURCE_QUERY_RENAME_COMMANDS.operationsList, queryId },
    ),
  );
}

async function stopWatches(sourceIds: ReadonlyArray<string>): Promise<void> {
  await browser.tauri.execute(
    ({ core }, ids) =>
      Promise.all(ids.map((rootId) => core.invoke('library_e2e_stop_source_watch', { rootId }))),
    sourceIds,
  );
}

async function files(): Promise<string[]> {
  const bytes = await readFile(join(fixtureDirectory, 'restart.png'));
  return Promise.all(
    paths.map(async (path) => {
      const names = await readdir(path);
      expect(names).toHaveLength(1);
      const name = names[0]!;
      expect((await readFile(join(path, name))).equals(bytes)).toBe(true);
      return name;
    }),
  );
}

async function openRename(template: string): Promise<void> {
  await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getBrowseAssets');
    const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
    if (typeof read !== 'function' || typeof select !== 'function')
      throw new Error('Missing query selection');
    const rows = Reflect.apply(read, bridge, []);
    if (!Array.isArray(rows) || rows.length !== 2) throw new Error('Expected two query locations');
    Reflect.apply(select, bridge, [rows.map((row) => Reflect.get(row ?? {}, 'displayItemId'))]);
  });
  await $('[data-testid="command-palette-trigger"]').click();
  await $('[data-testid="command-palette-input"]').setValue('Renommer');
  await $('[data-testid="command-rename-selection"]').click();
  await $('[data-testid="rename-panel"]').waitForDisplayed();
  await $('[data-testid="rename-template"]').setValue(template);
  await $('[data-testid="rename-preview"]').click();
  await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
}

async function undoFromHistory(): Promise<void> {
  await $('[data-testid="rename-history-undo"]').click();
  await expect($('[data-testid="rename-report-count"]')).toHaveText('2');
  await $('[data-testid="rename-undo-preview"]').click();
  await expect($('[data-testid="rename-preview-count"]')).toHaveText('2');
  await $('[data-testid="rename-undo-confirm"]').click();
  await expect($('[data-testid="rename-undo-complete"]')).toHaveText('2 noms d’origine rétablis');
  await $('[data-testid="rename-close"]').click();
}

describe(`aggregate rename journal restart (${phase})`, () => {
  if (phase === 'seed') {
    it('persists a completed batch and a durably interrupted batch from the real panel', async function () {
      this.timeout(120_000);
      const bytes = await readFile(join(directory, 'restart.png'));
      await Promise.all(
        paths.map(async (path) => {
          await mkdir(path);
          await writeFile(join(path, 'before.png'), bytes);
        }),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }, folders) => {
        const grant = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const choose = Reflect.get(bridge ?? {}, 'setSourceFolderGrantSelection');
        if (typeof choose !== 'function') throw new Error('Missing native picker bridge');
        Reflect.apply(choose, bridge, [grant]);
      }, paths);
      await $('[data-testid="library-add-folder"]').click();
      await browser.waitUntil(async () => (await view()).assets.length === 2);
      const initial = await view();
      expect(initial.query.sourceIds).toHaveLength(2);
      await stopWatches(initial.query.sourceIds);
      await openRename('completed-{seq:00}.{ext}');
      await $('[data-testid="rename-confirm"]').click();
      await expect($('[data-testid="rename-complete"]')).toHaveText('2 fichiers renommés');
      const completedNames = await files();
      expect(completedNames.toSorted()).toEqual(['completed-01.png', 'completed-02.png']);
      await $('[data-testid="rename-close"]').click();
      const completed = (await history(initial.query.queryId)).operations[0];
      expect(completed).toMatchObject({ state: 'completed', availableAction: 'undo', entryCount: 2 });

      await openRename('recovered-{seq:00}.{ext}');
      await browser.tauri.execute(({ core }) => core.invoke('rename_e2e_arm_interrupt_after_prepare'));
      await $('[data-testid="rename-confirm"]').click();
      await expect($('[data-testid="rename-error"]')).toHaveText(expect.stringContaining('Réessayez'));
      await $('[data-testid="rename-close"]').waitForEnabled();
      await $('[data-testid="rename-close"]').click();
      await $('[data-testid="rename-history-resume"]').waitForDisplayed();
      expect(await files()).toEqual(completedNames);
      const interrupted = (await history(initial.query.queryId)).operations[0];
      expect(interrupted).toMatchObject({ state: 'prepared', availableAction: 'resume', entryCount: 2 });
      expect(interrupted?.operationId).not.toBe(completed?.operationId);
      const current = await bookmark();
      expect(current.queryId).toBe(initial.query.queryId);
      expect(current.selectedItemIds).toHaveLength(2);
      await writeFile(
        statePath,
        JSON.stringify({
          processId: await processId(),
          bookmark: current,
          sourceIds: initial.query.sourceIds,
          completedOperationId: completed?.operationId,
          interruptedOperationId: interrupted?.operationId,
          completedNames,
        }),
      );
    });
  } else {
    it('recovers the interrupted batch at startup and undoes both persisted batches through the panel', async function () {
      this.timeout(120_000);
      const state = decodeState(JSON.parse(await readFile(statePath, 'utf8')));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const pid = await processId();
      expect(pid).not.toBe(state.processId);
      await browser.waitUntil(async () => (await view()).assets.length === 2);
      const restored = await view();
      expect(restored.query.queryId).toBe(state.bookmark.queryId);
      expect(restored.query.sourceIds).toEqual(state.sourceIds);
      expect((await bookmark()).selectedItemIds).toEqual(state.bookmark.selectedItemIds);
      await stopWatches(state.sourceIds);
      const operations = (await history(state.bookmark.queryId)).operations;
      expect(
        operations.find((operation) => operation.operationId === state.completedOperationId),
      ).toMatchObject({ state: 'completed', availableAction: 'undo' });
      expect(
        operations.find((operation) => operation.operationId === state.interruptedOperationId),
      ).toMatchObject({ state: 'completed', availableAction: 'undo' });
      expect((await files()).toSorted()).toEqual(['recovered-01.png', 'recovered-02.png']);
      await undoFromHistory();
      expect(await files()).toEqual(state.completedNames);
      await undoFromHistory();
      expect(await files()).toEqual(['before.png', 'before.png']);
      const final = (await history(state.bookmark.queryId)).operations;
      for (const parentOperationId of [state.interruptedOperationId, state.completedOperationId]) {
        expect(
          final.find((operation) => operation.operationId === parentOperationId)?.availableAction,
        ).toBeNull();
        expect(final.find((operation) => operation.parentOperationId === parentOperationId)).toMatchObject({
          kind: 'undo',
          state: 'completed',
          entryCount: 2,
        });
      }
      await writeFile(statePath, JSON.stringify({ ...state, processId: pid }));
    });
  }
});
