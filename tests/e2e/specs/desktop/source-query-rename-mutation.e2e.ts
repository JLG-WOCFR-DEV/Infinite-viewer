import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { Schema } from 'effect';
import {
  SourceQueryRenamePreviewResultSchema,
  SourceQueryRenameMutationResultSchema,
  SourceQueryRenameResumePrepareResultSchema,
  SourceQueryRenameOperationReportSchema,
} from '@infinite-viewer/contracts';

describe('native aggregate rename mutation commands', () => {
  it('executes one two-folder batch, excludes root confirmations, undoes and resumes after source removal', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-query-rename-mutation-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await Promise.all(
        paths.map(async (path) => {
          await mkdir(path);
          await writeFile(join(path, 'before.png'), bytes);
        }),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(async ({ core }, folders) => {
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing progress callback');
        const callback = Reflect.apply(transform, internals, [() => undefined]);
        const grant = await core.invoke('library_e2e_grant_folders', { paths: folders });
        const batch = await core.invoke('library_prepare_source_folders', { batchGrantId: grant });
        const roots = Reflect.get(batch ?? {}, 'sourceIds');
        const grants = Reflect.get(batch ?? {}, 'scanGrants');
        if (!Array.isArray(roots) || !Array.isArray(grants)) throw new Error('Missing explicit source batch');
        Reflect.set(window, '__sourceQueryMutationTestRoots', roots);
        for (const entry of grants) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Drive the actual bounded native scan admission in source order.
          await core.invoke('library_scan_source', {
            payload: {
              rootId: Reflect.get(entry ?? {}, 'rootId'),
              folderGrantId: Reflect.get(entry ?? {}, 'folderGrantId'),
              scanId: crypto.randomUUID(),
            },
            onProgress: `__CHANNEL__:${String(callback)}`,
          });
        }
        await Promise.all(
          roots.map((rootId: string) => core.invoke('library_e2e_stop_source_watch', { rootId })),
        );
        const query = await core.invoke('library_create_source_query', { sourceIds: roots });
        const queryId = String(Reflect.get(query ?? {}, 'queryId'));
        const revision = String(Reflect.get(query ?? {}, 'revision'));
        const filter = { minimumRating: null, favoriteOnly: false, label: null };
        const sort = { field: 'name', direction: 'asc' };
        const page = await core.invoke('library_browse_source_query', {
          payload: { queryId, expectedRevision: Number(revision), filter, sort, offset: 0, limit: 2 },
        });
        const items = Reflect.get(page ?? {}, 'items');
        if (!Array.isArray(items) || items.length !== 2)
          throw new Error('Missing aggregate display identities');
        const itemIds = items.toReversed().map((item) => Reflect.get(item ?? {}, 'itemId'));
        const call = (command: string, payload: unknown) => core.invoke(command, { payload });
        const rejected = async (command: string, payload: unknown) => {
          try {
            await call(command, payload);
            return null;
          } catch (error) {
            return error;
          }
        };
        const preview = await call('rename_source_query_preview', {
          queryId,
          expectedRevision: revision,
          itemIds,
          filter,
          sort,
          template: 'after-{seq:00}.{ext}',
        });
        const confirmation = {
          queryId,
          expectedRevision: revision,
          operationId: Reflect.get(preview ?? {}, 'operationId'),
          previewToken: Reflect.get(preview ?? {}, 'previewToken'),
          planHash: Reflect.get(preview ?? {}, 'planHash'),
        };
        const foreign = await rejected('rename_source_query_execute', {
          ...confirmation,
          queryId: crypto.randomUUID(),
        });
        const completed = await call('rename_source_query_execute', confirmation);
        const replay = await call('rename_source_query_execute', confirmation);
        const rootConfirmation = await rejected('rename_execute', {
          previewId: confirmation.operationId,
          planHash: confirmation.planHash,
        });
        const rootHistory = await call('rename_operations_list', { rootId: roots[0], limit: 100 });
        const updatedQuery = await core.invoke('library_read_source_query', { queryId });
        const undo = await call('rename_source_query_undo_preview', {
          queryId,
          expectedRevision: String(Reflect.get(updatedQuery ?? {}, 'revision')),
          completedOperationId: confirmation.operationId,
        });
        const undone = await call('rename_source_query_execute', {
          queryId,
          expectedRevision: Reflect.get(undo ?? {}, 'expectedRevision'),
          operationId: Reflect.get(undo ?? {}, 'operationId'),
          previewToken: Reflect.get(undo ?? {}, 'previewToken'),
          planHash: Reflect.get(undo ?? {}, 'planHash'),
        });
        const current = await core.invoke('library_read_source_query', { queryId });
        const interrupted = await call('rename_source_query_preview', {
          queryId,
          expectedRevision: String(Reflect.get(current ?? {}, 'revision')),
          itemIds,
          filter,
          sort,
          template: 'resumed-{seq:00}.{ext}',
        });
        await core.invoke('rename_e2e_arm_interrupt_after_prepare');
        const interruption = await rejected('rename_source_query_execute', {
          queryId,
          expectedRevision: Reflect.get(interrupted ?? {}, 'expectedRevision'),
          operationId: Reflect.get(interrupted ?? {}, 'operationId'),
          previewToken: Reflect.get(interrupted ?? {}, 'previewToken'),
          planHash: Reflect.get(interrupted ?? {}, 'planHash'),
        });
        const operationId = String(Reflect.get(interrupted ?? {}, 'operationId'));
        const status = await call('rename_source_query_operation_status', { queryId, operationId });
        const resume = await call('rename_source_query_resume_prepare', {
          queryId,
          operationId,
          revision: Reflect.get(status ?? {}, 'revision'),
        });
        await core.invoke('library_remove_chosen_source', { rootId: roots[1] });
        const resumed = await call('rename_source_query_resume_execute', resume);
        const resumedReplay = await call('rename_source_query_resume_execute', resume);
        const report = await call('rename_source_query_operation_report', { queryId, operationId });
        return {
          roots,
          preview,
          foreign,
          completed,
          replay,
          rootConfirmation,
          rootHistory,
          undo,
          undone,
          interruption,
          resume,
          resumed,
          resumedReplay,
          report,
        };
      }, paths);
      const options = { onExcessProperty: 'error' } as const;
      const preview = Schema.decodeUnknownSync(SourceQueryRenamePreviewResultSchema, options)(proof.preview);
      expect(preview.entryCount).toBe(2);
      expect(preview.entries[0]?.rootId).toBe(proof.roots[1]);
      expect(preview.entries.map((entry) => entry.targetName)).toEqual(['after-01.png', 'after-02.png']);
      expect(Reflect.get(proof.foreign ?? {}, 'code')).toBe('stalePreview');
      expect(Reflect.get(proof.rootConfirmation ?? {}, 'code')).toBe('stalePreview');
      expect(Reflect.get(proof.rootHistory ?? {}, 'operations')).toEqual([]);
      const completed = Schema.decodeUnknownSync(
        SourceQueryRenameMutationResultSchema,
        options,
      )(proof.completed);
      expect(completed.state).toBe('completed');
      expect(proof.replay).toEqual(proof.completed);
      expect(
        Schema.decodeUnknownSync(SourceQueryRenamePreviewResultSchema, options)(proof.undo).entryCount,
      ).toBe(2);
      expect(
        Schema.decodeUnknownSync(SourceQueryRenameMutationResultSchema, options)(proof.undone).state,
      ).toBe('completed');
      expect(Reflect.get(proof.interruption ?? {}, 'code')).toBe('indeterminate');
      Schema.decodeUnknownSync(SourceQueryRenameResumePrepareResultSchema, options)(proof.resume);
      expect(
        Schema.decodeUnknownSync(SourceQueryRenameMutationResultSchema, options)(proof.resumed).state,
      ).toBe('completed');
      expect(proof.resumedReplay).toEqual(proof.resumed);
      const report = Schema.decodeUnknownSync(SourceQueryRenameOperationReportSchema, options)(proof.report);
      expect(new Set(report.entries.map((entry) => entry.rootId))).toEqual(new Set(proof.roots));
      expect((await readFile(join(paths[0]!, 'resumed-02.png'))).equals(bytes)).toBe(true);
      expect((await readFile(join(paths[1]!, 'resumed-01.png'))).equals(bytes)).toBe(true);
    } finally {
      await browser.tauri.execute(async ({ core }) => {
        const roots = Reflect.get(window, '__sourceQueryMutationTestRoots');
        if (Array.isArray(roots))
          await Promise.all(
            roots.map(async (rootId: string) => {
              await core.invoke('library_e2e_stop_source_watch', { rootId });
              await core.invoke('library_remove_chosen_source', { rootId });
            }),
          );
        Reflect.deleteProperty(window, '__sourceQueryMutationTestRoots');
      });
      await rm(directory, { recursive: true, force: true });
    }
  });
});
