import { expect } from '@wdio/globals';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { writeTinyPngCorpus } from '../../native-library-fixture-support';

describe('native dropped source admission', () => {
  before(async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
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
});
