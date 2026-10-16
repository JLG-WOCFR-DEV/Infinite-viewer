import { expect } from '@wdio/globals';
import { mkdir, mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

describe('native rename shared scan permit', () => {
  it('waits for a paused scan of another folder before publishing a confirmed rename', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-rename-scan-permit-'));
    const scanFolder = join(directory, 'scan');
    const renameFolder = join(directory, 'rename');
    const bytes = await readFile(
      resolve(
        import.meta.dirname,
        '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
      ),
    );
    try {
      await mkdir(scanFolder);
      await mkdir(renameFolder);
      await Promise.all(
        Array.from({ length: 300 }, (_, index) => writeFile(join(scanFolder, `${index}.png`), bytes)),
      );
      await writeFile(join(renameFolder, 'before.png'), bytes);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const proof = await browser.tauri.execute(
        async ({ core }, paths) => {
          const internals = Reflect.get(window, '__TAURI_INTERNALS__');
          const transform = Reflect.get(internals ?? {}, 'transformCallback');
          if (typeof transform !== 'function') throw new Error('Missing progress callback');
          const idleCallback = Reflect.apply(transform, internals, [() => undefined]);
          const renameGrant = await core.invoke('library_e2e_grant_folder', { path: paths[1] });
          const renamedSource = await core.invoke('library_scan_folder', {
            folderGrantId: renameGrant,
            scanId: crypto.randomUUID(),
            onProgress: `__CHANNEL__:${String(idleCallback)}`,
          });
          const rootId = String(Reflect.get(renamedSource ?? {}, 'rootId'));
          Reflect.set(window, '__renameScanPermitRoots', [rootId]);
          await core.invoke('library_e2e_stop_source_watch', { rootId });
          const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 1 });
          const assets = Reflect.get(page ?? {}, 'assets');
          if (!Array.isArray(assets) || assets.length !== 1) throw new Error('Missing rename fixture');
          const preview = await core.invoke('rename_preview', {
            payload: {
              rootId,
              template: 'after.{ext}',
              selections: [
                {
                  assetId: Reflect.get(assets[0] ?? {}, 'assetId'),
                  locationKey: Reflect.get(assets[0] ?? {}, 'locationKey'),
                },
              ],
            },
          });
          const scanId = crypto.randomUUID();
          let reachedBatch: (() => void) | undefined;
          const batch = new Promise<void>((resolveBatch) => {
            reachedBatch = resolveBatch;
          });
          const callback = Reflect.apply(transform, internals, [
            (raw: unknown) => {
              if (typeof raw !== 'object' || raw === null) return;
              const progress = Reflect.get(raw ?? {}, 'message');
              if (
                Reflect.get(progress ?? {}, 'scanId') === scanId &&
                Number(Reflect.get(progress ?? {}, 'processedCount')) >= 256
              )
                reachedBatch?.();
            },
          ]);
          const grant = await core.invoke('library_e2e_grant_folder', { path: paths[0] });
          await core.invoke('library_e2e_arm_scan_pause', { scanId });
          const scanning = core.invoke('library_scan_folder', {
            folderGrantId: grant,
            scanId,
            onProgress: `__CHANNEL__:${String(callback)}`,
          });
          let rename: Promise<unknown> | undefined;
          try {
            await Promise.race([
              batch,
              scanning.then(() => {
                throw new Error('Scan finished before its paused batch');
              }),
              new Promise<never>((_resolve, reject) =>
                setTimeout(() => reject(new Error('Scan did not reach its paused batch')), 5000),
              ),
            ]);
            let renameSettled = false;
            rename = core
              .invoke('rename_execute', {
                payload: {
                  previewId: Reflect.get(preview ?? {}, 'previewId'),
                  planHash: Reflect.get(preview ?? {}, 'planHash'),
                },
              })
              .finally(() => {
                renameSettled = true;
              });
            // The scan owns the gate at a real publication barrier, independently of rename's folder.
            await new Promise((resolveWait) => setTimeout(resolveWait, 150));
            const settledWhileScanPaused = renameSettled;
            const requests = await core.invoke('library_source_scan_snapshot');
            await core.invoke('library_e2e_release_scan_pause', { scanId });
            const scanned = await scanning;
            const scanRootId = String(Reflect.get(scanned ?? {}, 'rootId'));
            Reflect.set(window, '__renameScanPermitRoots', [rootId, scanRootId]);
            const completed = await rename;
            return { settledWhileScanPaused, requests, scanId, completed };
          } finally {
            await core.invoke('library_e2e_release_scan_pause', { scanId });
            await scanning;
            if (rename) await rename;
          }
        },
        [scanFolder, renameFolder],
      );
      expect(proof.settledWhileScanPaused).toBe(false);
      expect(
        Array.isArray(proof.requests) &&
          proof.requests.some(
            (request) =>
              Reflect.get(request ?? {}, 'scanId') === proof.scanId &&
              Reflect.get(request ?? {}, 'state') === 'running',
          ),
      ).toBe(true);
      expect(Reflect.get(proof.completed ?? {}, 'state')).toBe('completed');
      expect((await readFile(join(renameFolder, 'after.png'))).equals(bytes)).toBe(true);
      expect((await readFile(join(scanFolder, '0.png'))).equals(bytes)).toBe(true);
    } finally {
      await browser.tauri.execute(async ({ core }) => {
        const roots = Reflect.get(window, '__renameScanPermitRoots');
        if (Array.isArray(roots))
          await Promise.all(
            roots.map((rootId: string) => core.invoke('library_e2e_stop_source_watch', { rootId })),
          );
        Reflect.deleteProperty(window, '__renameScanPermitRoots');
      });
      await rm(directory, { recursive: true, force: true });
    }
  });
});
