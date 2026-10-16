import { expect } from '@wdio/globals';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native history from an owned persisted receipt', () => {
  it('restores the recovered row, forgets its metadata and preserves exact file bytes', async () => {
    const root = process.env['INFINITE_VIEWER_E2E_TRASH_HISTORY_ROOT'];
    if (!root) throw new Error('The isolated history fixture runner is required.');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await $('[data-testid="viewer-options-trigger"]').click();
    await $('[data-testid="trash-history-open"]').click();
    const row = $('[data-testid^="trash-history-row-"]');
    await row.waitForDisplayed();
    await expect(row).toHaveText(expect.stringContaining('image.png'));
    await row.$('[data-testid="trash-history-apply"]').waitForEnabled();
    await row.$('[data-testid="trash-history-apply"]').click();
    await browser.waitUntil(async () => (await row.getText()).includes('Restauré'));
    await row.$('[data-testid="trash-history-forget"]').waitForEnabled();
    await row.$('[data-testid="trash-history-forget"]').click();
    await expect($('[data-testid="trash-history-confirm"]')).toHaveText(
      expect.stringContaining('Le fichier reste à son emplacement'),
    );
    await $('[data-testid="trash-history-confirm-forget"]').click();
    await row.waitForExist({ reverse: true });
    await $('[data-testid="trash-history-close"]').click();
    const [source, expected] = await Promise.all([
      readFile(join(root, 'source', 'image.png')),
      readFile(join(root, 'owned-expected.png')),
    ]);
    expect(source.equals(expected)).toBe(true);
    const history = await browser.tauri.execute(({ core }) =>
      core.invoke('photo_read_trash_history', { payload: { cursor: null } }),
    );
    expect(Reflect.get(history ?? {}, 'total')).toBe(0);
    expect(Reflect.get(history ?? {}, 'active')).toBe(0);
  });
});
