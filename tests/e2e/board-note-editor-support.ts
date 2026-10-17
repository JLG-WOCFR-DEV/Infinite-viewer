import { $, browser, expect } from '@wdio/globals';

/** WebDriver elementClear does not emit input; use the same editing path as a keyboard user. */
export async function replaceBoardNoteDraft(text: string): Promise<void> {
  const field = $('[data-testid="board-note-draft"]');
  await field.click();
  const primary = (await browser.execute(() => /Mac/u.test(navigator.platform))) ? '\uE03D' : '\uE009';
  await browser.keys([primary, 'a']);
  await browser.keys('Backspace');
  await expect(field).toHaveValue('', { trim: false });
  if (text.length > 0) await field.addValue(text);
  await expect(field).toHaveValue(text, { trim: false });
}
