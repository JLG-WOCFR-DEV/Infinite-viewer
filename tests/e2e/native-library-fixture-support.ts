import { expect } from '@wdio/globals';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';

export async function writeTinyPngCorpus(root: string, count: number): Promise<void> {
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

export function browseLocationKeys(page: unknown): string[] {
  const assets = Reflect.get(page ?? {}, 'assets');
  if (!Array.isArray(assets)) return [];
  return assets.map((asset) => String(Reflect.get(asset ?? {}, 'locationKey')));
}

export async function openNativeRenameFromSelection(locationKeys: ReadonlyArray<string>): Promise<void> {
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
