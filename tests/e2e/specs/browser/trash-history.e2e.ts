import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';
import { showBalancedChrome } from '../../viewer-ui-support';
const id = (index: number) => `91000000-0000-4000-8000-${String(index).padStart(12, '0')}`;
const entry = (index: number, state = 'trashed', failureCode: string | null = null) => ({
  operationId: id(index),
  fileName: `photo-${index}.png`,
  state,
  failureCode,
  updatedAtMs: 1_791_846_000_000,
});
async function fixture(entries: unknown[], failure: 'read' | 'apply' | null = null, delayMs = 0) {
  await browser.execute(
    (rows, fail, delay) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'setTrashHistory');
      if (typeof set !== 'function') throw new Error('Missing owned history fixture');
      Reflect.apply(set, bridge, [rows, fail, delay]);
    },
    entries,
    failure,
    delayMs,
  );
}
async function openHistory() {
  await $('[data-testid="viewer-options-trigger"]').click();
  await $('[data-testid="trash-history-open"]').click();
  await $('[data-testid="trash-history-panel"]').waitForDisplayed();
  await $('[data-testid="trash-history-refresh"]').waitForEnabled();
}
const row = (index: number) => $(`[data-testid="trash-history-row-${id(index)}"]`);
async function actionCount() {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const get = Reflect.get(bridge ?? {}, 'getTrashHistoryActions');
    if (typeof get !== 'function') throw new Error('Missing owned history actions');
    const actions: unknown = Reflect.apply(get, bridge, []);
    if (!Array.isArray(actions)) throw new Error('Invalid history actions');
    return actions.length;
  });
}
const measure = () =>
  browser.execute(() => {
    const dialog = document.querySelector('[data-testid="trash-history-panel"]');
    if (!(dialog instanceof HTMLElement)) throw new Error('Missing dialog');
    return {
      overflow: dialog.scrollWidth > dialog.clientWidth,
      color: getComputedStyle(dialog).backgroundColor,
    };
  });
describe('recoverable trash history', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await fixture([]);
  });
  it('opens an empty history without a library and restores keyboard focus on close', async () => {
    await $('[data-testid="command-palette-trigger"]').click();
    await $('[data-testid="command-palette-input"]').setValue('Historique de corbeille');
    await $('[data-testid="command-trash-history"]').click();
    await $('[data-testid="trash-history-panel"]').waitForDisplayed();
    await browser.keys('Tab');
    expect(
      await browser.execute(() =>
        document.querySelector('[data-testid="trash-history-panel"]')?.contains(document.activeElement),
      ),
    ).toBe(true);
    await expect($('[data-testid="trash-history-panel"]')).toHaveText(
      expect.stringContaining('Aucun fichier'),
    );
    await browser.keys('Escape');
    await expect($('[data-testid="trash-history-panel"]')).not.toExist();
    expect(await browser.execute(() => document.activeElement?.getAttribute('data-testid'))).toBe(
      'viewer-options-trigger',
    );
  });
  it('offers recovery for interrupted actions and never lets them be forgotten', async () => {
    await fixture([entry(1, 'moved', 'receipt-unavailable')]);
    await $('[data-testid="trash-recovery-open"]').waitForDisplayed();
    await $('[data-testid="trash-recovery-open"]').click();
    await row(1).waitForDisplayed();
    await expect(row(1).$('[data-testid="trash-history-forget"]')).not.toExist();
    await expect(row(1)).toHaveText(expect.stringContaining('l’accès au catalogue'));
    await row(1).$('[data-testid="trash-history-apply"]').click();
    await expect(row(1)).toHaveText(expect.stringContaining('À la corbeille'));
    await expect($('[data-testid="trash-recovery-open"]')).not.toExist();
  });
  it('keeps a refused restore visible and prevents duplicate actions while pending', async () => {
    await fixture([entry(1, 'trashed', 'source-unavailable')], 'apply', 700);
    await openHistory();
    await row(1).$('[data-testid="trash-history-apply"]').click();
    await expect(row(1).$('[data-testid="trash-history-apply"]')).toBeDisabled();
    await expect($('[data-testid="trash-history-error"]')).toHaveText(
      expect.stringContaining('reste à vérifier'),
    );
    await expect(row(1)).toHaveText(expect.stringContaining('nom du fichier est libre'));
    expect(await actionCount()).toBe(1);
    await fixture([entry(1)]);
    await row(1).$('[data-testid="trash-history-apply"]').waitForEnabled();
    await row(1).$('[data-testid="trash-history-apply"]').click();
    await expect(row(1)).toHaveText(expect.stringContaining('Restauré'));
    await expect($('[data-testid="trash-history-status"]')).toHaveText('Fichier restauré.');
  });
  it('confirms forgetting with a safe cancel and retains the file warning', async () => {
    await fixture([entry(1)]);
    await openHistory();
    await row(1).$('[data-testid="trash-history-forget"]').click();
    await expect($('[data-testid="trash-history-confirm"]')).toHaveText(
      expect.stringContaining('reste à la corbeille'),
    );
    await $('[data-testid="trash-history-cancel-forget"]').click();
    expect(await actionCount()).toBe(0);
    await row(1).$('[data-testid="trash-history-forget"]').click();
    await $('[data-testid="trash-history-confirm-forget"]').click();
    await expect(row(1)).not.toExist();
    await expect($('[data-testid="trash-history-status"]')).toHaveText(
      expect.stringContaining('n’a pas été supprimé'),
    );
    expect(await actionCount()).toBe(1);
  });
  it('bounds each page to twenty rows and refreshes after a read error', async () => {
    const entries = Array.from({ length: 21 }, (_, index) => entry(index + 1, 'restored'));
    await fixture(entries);
    await openHistory();
    expect(await $$('[data-testid^="trash-history-row-"]').length).toBe(20);
    await $('[data-testid="trash-history-next"]').click();
    await row(21).waitForDisplayed();
    expect(await $$('[data-testid^="trash-history-row-"]').length).toBe(1);
    await $('[data-testid="trash-history-previous"]').click();
    await row(1).waitForDisplayed();
    await $('[data-testid="trash-history-next"]').click();
    await row(21).waitForDisplayed();
    await fixture(entries, 'read');
    await expect($('[data-testid="trash-history-error"]')).toHaveText(expect.stringContaining('Actualisez'));
    await expect(row(21)).toBeDisplayed();
    await expect($('[data-testid="trash-history-panel"]')).toHaveText(expect.stringContaining('page 2'));
    await fixture(entries);
    await row(1).waitForDisplayed();
    await expect($('[data-testid="trash-history-error"]')).not.toExist();
  });
  it('keeps a long basename and controls inside the dialog in both themes', async () => {
    await fixture([
      { ...entry(1), fileName: `portfolio-${'longue-serie-'.repeat(18)}.png` },
      entry(2, 'restoring', 'source-unavailable'),
    ]);
    await mkdir('./artifacts/browser/screenshots', { recursive: true });
    await openHistory();
    const dark = await measure();
    expect(dark.overflow).toBe(false);
    await browser.saveScreenshot('./artifacts/browser/screenshots/trash-history-dark.png');
    await $('[data-testid="trash-history-close"]').click();
    await $('[data-testid="viewer-options-trigger"]').click();
    await $('[data-testid="theme-toggle"]').click();
    await openHistory();
    const light = await measure();
    expect(light.overflow).toBe(false);
    expect(light.color).not.toBe(dark.color);
    await browser.saveScreenshot('./artifacts/browser/screenshots/trash-history-light.png');
  });
});
