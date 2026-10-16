import {
  ChosenSourcesSchema,
  SourceFolderBatchSchema,
  SourceRemovalSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

describe('native source preparation lifecycle', () => {
  it('rejects late known and unresolved capabilities after retirement while admitting another source', async function () {
    this.timeout(60_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-preparation-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    let roots: string[] = [];
    try {
      await Promise.all(paths.map((path) => mkdir(path)));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const setup = await browser.tauri.execute(async ({ core }, folders) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: folders });
        return core.invoke('library_prepare_source_folders', { batchGrantId });
      }, paths);
      roots = [...Schema.decodeUnknownSync(SourceFolderBatchSchema)(setup).sourceIds];
      const proof = await browser.tauri.execute(
        async ({ core }, input) => {
          const requests = [crypto.randomUUID(), crypto.randomUUID()];
          await Promise.all(requests.map((scanId) => core.invoke('library_e2e_arm_scan_pause', { scanId })));
          const observe = (rootId: string | null, requestId: string) =>
            core
              .invoke('library_e2e_grant_suspended_folders', { paths: [input.paths[0]], rootId, requestId })
              .then(
                (grant) => ({ grant, error: null }),
                (error: unknown) => ({ grant: null, error: String(error) }),
              );
          const known = observe(input.roots[0]!, requests[0]!);
          const unresolved = observe(null, requests[1]!);
          try {
            let registered = false;
            for (let attempt = 0; attempt < 100; attempt += 1) {
              // oxlint-disable-next-line eslint/no-await-in-loop -- Observe both native preflight reservations before retirement.
              const snapshot = await core.invoke('library_e2e_folder_preparation_snapshot');
              if (Array.isArray(snapshot) && snapshot.length === 2) {
                registered = true;
                break;
              }
              // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling yields between lifecycle observations.
              await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
            }
            if (!registered) throw new Error('Directory preparations never reserved their capacity');
            const removal = await Promise.race([
              core.invoke('library_remove_chosen_source', { rootId: input.roots[0] }),
              new Promise<never>((_resolve, reject) =>
                setTimeout(
                  () => reject(new Error('Retirement waited for suspended directory metadata')),
                  1_500,
                ),
              ),
            ]);
            const held = await core.invoke('library_e2e_folder_preparation_snapshot');
            const otherId = await core.invoke('library_e2e_grant_folders', { paths: [input.paths[1]] });
            const other = await core.invoke('library_prepare_source_folders', { batchGrantId: otherId });
            await Promise.all(
              requests.map((scanId) => core.invoke('library_e2e_release_scan_pause', { scanId })),
            );
            const outcomes = await Promise.all([known, unresolved]);
            const idle = await core.invoke('library_e2e_folder_preparation_snapshot');
            const freshId = await core.invoke('library_e2e_grant_folders', { paths: [input.paths[0]] });
            const fresh = await core.invoke('library_prepare_source_folders', { batchGrantId: freshId });
            return { removal, held, other, outcomes, idle, fresh };
          } finally {
            await Promise.all(
              requests.map((scanId) => core.invoke('library_e2e_release_scan_pause', { scanId })),
            );
          }
        },
        { paths, roots },
      );
      expect(Schema.decodeUnknownSync(SourceRemovalSchema)(proof.removal).removed).toBe(true);
      expect(proof.held).toHaveLength(2);
      expect(
        proof.outcomes.every((outcome) => outcome.grant === null && typeof outcome.error === 'string'),
      ).toBe(true);
      expect(Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.other).sourceIds).toEqual([roots[1]]);
      expect(Schema.decodeUnknownSync(SourceFolderBatchSchema)(proof.fresh).sourceIds).toEqual([roots[0]]);
      expect(proof.idle).toEqual([]);
      expect(JSON.stringify(proof)).not.toContain(directory);
    } finally {
      try {
        await browser.tauri.execute(
          async ({ core }, ids) =>
            Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
          roots,
        );
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  });

  it('releases the choice mutation gate before probing availability in a response', async function () {
    this.timeout(60_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-availability-'));
    let root: string | null = null;
    try {
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      root = await browser.tauri.execute(async ({ core }, path) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: [path] });
        const batch = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const ids = Reflect.get(batch ?? {}, 'sourceIds');
        if (!Array.isArray(ids)) throw new Error('Missing availability source');
        return String(ids[0]);
      }, directory);
      const proof = await browser.tauri.execute(async ({ core }, rootId) => {
        await core.invoke('library_e2e_arm_source_availability', { rootId, requestId: crypto.randomUUID() });
        const delayed = core.invoke('library_choose_catalog_sources', { sourceIds: [rootId] });
        try {
          let waiting = false;
          for (let attempt = 0; attempt < 100; attempt += 1) {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Observe the suspended availability probe after the real choice mutation.
            const snapshot = await core.invoke('library_e2e_source_availability_snapshot');
            if (
              Array.isArray(snapshot) &&
              snapshot.some((entry) => Array.isArray(entry) && entry[0] === rootId && entry[2] === true)
            ) {
              waiting = true;
              break;
            }
            // oxlint-disable-next-line eslint/no-await-in-loop -- Bounded polling yields between native lifecycle observations.
            await new Promise((resolvePoll) => setTimeout(resolvePoll, 10));
          }
          if (!waiting) throw new Error('Availability response never reached its suspended probe');
          const removal = await Promise.race([
            core.invoke('library_remove_chosen_source', { rootId }),
            new Promise<never>((_resolve, reject) =>
              setTimeout(
                () => reject(new Error('Retirement waited for the response availability probe')),
                1_500,
              ),
            ),
          ]);
          const current = await core.invoke('library_list_chosen_sources');
          await core.invoke('library_e2e_release_source_availability', { rootId });
          const earlierSnapshot = await delayed;
          return { removal, current, earlierSnapshot };
        } finally {
          await core.invoke('library_e2e_release_source_availability', { rootId });
        }
      }, root);
      expect(Schema.decodeUnknownSync(SourceRemovalSchema)(proof.removal).removed).toBe(true);
      expect(
        Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.current).some((source) => source.rootId === root),
      ).toBe(false);
      // The reply describes its earlier committed mutation; chrome must fence older replies by intent.
      expect(
        Schema.decodeUnknownSync(ChosenSourcesSchema)(proof.earlierSnapshot).some(
          (source) => source.rootId === root,
        ),
      ).toBe(true);
      expect(JSON.stringify(proof)).not.toContain(directory);
    } finally {
      try {
        if (root)
          await browser.tauri.execute(
            async ({ core }, rootId) => core.invoke('library_remove_chosen_source', { rootId }),
            root,
          );
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  });
});
