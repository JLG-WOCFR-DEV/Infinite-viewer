import { expect } from '@wdio/globals';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';

const execFileAsync = promisify(execFile);
const session = (page: unknown) => Reflect.get(Reflect.get(page ?? {}, 'snapshot') ?? {}, 'sessionId');

describe('native source intake routing', () => {
  it('opens a dropped batch together, rejects duplicates and protects a newer direct image', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-source-intake-'));
    const paths = [join(directory, 'first'), join(directory, 'second')];
    let roots: string[] = [];
    try {
      const bytes = await readFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
      );
      await Promise.all(paths.map((path) => mkdir(path)));
      await Promise.all(paths.map((path, index) => writeFile(join(path, `image${index}.png`), bytes)));
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(async ({ core }) => {
        const previous = await core.invoke('library_list_chosen_sources');
        if (!Array.isArray(previous)) throw new Error('Missing fixture source registry');
        await Promise.all(
          previous.map((source) =>
            core.invoke('library_remove_chosen_source', {
              rootId: Reflect.get(source ?? {}, 'rootId'),
            }),
          ),
        );
      });
      await browser.tauri.execute(
        async ({ core }, folders) => core.invoke('library_e2e_drop_paths', { paths: folders }),
        paths,
      );
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('2');
      await browser.waitUntil(
        async () => {
          const grid = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_grid_snapshot'));
          return Reflect.get(grid ?? {}, 'total') === 2;
        },
        { timeout: 30_000, timeoutMsg: 'Dropped folders did not reach the native viewport' },
      );
      const sources = await browser.tauri.execute(async ({ core }) =>
        core.invoke('library_list_chosen_sources'),
      );
      if (!Array.isArray(sources)) throw new Error('Missing chosen sources');
      roots = sources.map((source) => String(Reflect.get(source ?? {}, 'rootId')));
      expect(sources.map((source) => Reflect.get(source ?? {}, 'name'))).toEqual(['first', 'second']);
      expect(await $('body').getText()).not.toContain(directory);
      if (process.platform === 'darwin') {
        const bundle = process.env['INFINITE_VIEWER_E2E_APP_BUNDLE'];
        if (!bundle) throw new Error('Missing native E2E bundle');
        await execFileAsync('/usr/bin/open', ['-a', bundle, paths[0]!]);
        await expect($(`[data-testid="library-source-${roots[0]}"]`)).toHaveAttribute('aria-current', 'page');
        await expect($('[data-testid="library-total"]')).toHaveText('1');
        await browser.tauri.execute(
          async ({ core }, folders) => core.invoke('library_e2e_drop_paths', { paths: folders }),
          paths,
        );
        await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
        await expect($('[data-testid="library-total"]')).toHaveText('2');
      }

      await browser.tauri.execute(
        async ({ core }, folders) =>
          core.invoke('library_e2e_drop_paths', { paths: [folders[0], folders[0]] }),
        paths,
      );
      await expect($('[data-testid="source-management-error"]')).toHaveText(
        expect.stringContaining('doublons'),
      );
      await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
      await expect($('[data-testid="library-total"]')).toHaveText('2');

      const proof = await browser.tauri.execute(
        async ({ core }, path) => {
          const older = await core.invoke('library_capture_source_intent');
          const opened = await core.invoke('viewer_e2e_open_path', { path });
          let staleRejected = false;
          try {
            await core.invoke('viewer_retire', { expectedOpenRevision: older });
          } catch {
            staleRejected = true;
          }
          const current = await core.invoke('viewer_snapshot');
          return { opened, current, staleRejected };
        },
        join(paths[1]!, 'image1.png'),
      );
      expect(proof.staleRejected).toBe(true);
      expect(session(proof.current)).toBe(session(proof.opened));
      const openedRevision = Number(Reflect.get(proof.opened ?? {}, 'publicationRevision'));
      const currentRevision = Number(Reflect.get(proof.current ?? {}, 'publicationRevision'));
      expect(Number.isSafeInteger(openedRevision)).toBe(true);
      expect(openedRevision).toBeGreaterThan(0);
      expect(currentRevision).toBeGreaterThan(openedRevision);
      await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
      await browser.execute(async () => {
        const api: Window['__TAURI__'] = Reflect.get(window, '__TAURI__');
        const listen = api?.event?.listen;
        if (!listen) throw new Error('Missing native event subscription');
        const seen: number[] = [];
        const stop = await listen('viewer://snapshot', ({ payload }) => {
          seen.push(Number(Reflect.get(payload ?? {}, 'publicationRevision')));
        });
        Reflect.set(window, 'ivPublicationProof', { seen, stop });
      });
      await $(`[data-testid="library-source-${roots[0]}"]`).click();
      await expect($(`[data-testid="library-source-${roots[0]}"]`)).toHaveAttribute('aria-current', 'page');
      expect(await browser.tauri.execute(async ({ core }) => core.invoke('viewer_snapshot'))).toBeNull();
      await browser.tauri.execute(
        async ({ core }, page) => core.invoke('viewer_e2e_republish', { page }),
        proof.opened,
      );
      await browser.waitUntil(
        async () =>
          browser.execute((revision) => {
            const observed = Reflect.get(window, 'ivPublicationProof');
            const seen = Reflect.get(observed ?? {}, 'seen');
            return Array.isArray(seen) && seen.includes(revision);
          }, openedRevision),
        { timeoutMsg: 'The stale native publication was not delivered' },
      );
      await expect($(`[data-testid="library-source-${roots[0]}"]`)).toHaveAttribute('aria-current', 'page');
      await browser.tauri.execute(
        async ({ core }, path) => core.invoke('viewer_e2e_open_path', { path }),
        join(paths[1]!, 'image1.png'),
      );
      await expect($('[data-testid="inspector-name"]')).toHaveText('image1.png');
      expect((await readFile(join(paths[0]!, 'image0.png'))).equals(bytes)).toBe(true);
      expect((await readFile(join(paths[1]!, 'image1.png'))).equals(bytes)).toBe(true);
    } finally {
      await browser.execute(() => {
        const proof = Reflect.get(window, 'ivPublicationProof');
        const stop = Reflect.get(proof ?? {}, 'stop');
        if (typeof stop === 'function') Reflect.apply(stop, proof, []);
        Reflect.deleteProperty(window, 'ivPublicationProof');
      });
      await browser.execute(() => localStorage.removeItem('infinite-viewer.source-query-resume.v1'));
      if (roots.length)
        await browser.tauri.execute(
          async ({ core }, ids) =>
            Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
          roots,
        );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
