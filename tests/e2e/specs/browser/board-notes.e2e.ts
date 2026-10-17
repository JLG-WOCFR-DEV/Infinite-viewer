import { replaceBoardNoteDraft } from '../../board-note-editor-support';
import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';
import { Schema } from 'effect';
import { showBalancedChrome, chooseViewerOption } from '../../viewer-ui-support';

async function noteOutcome(value: 'revision' | 'lostReply' | null) {
  await browser.execute((outcome) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const set = Reflect.get(bridge ?? {}, 'setBoardNoteOutcome');
    if (typeof set !== 'function') throw new Error('Missing owned note fixture');
    Reflect.apply(set, bridge, [outcome]);
  }, value);
}
async function notes() {
  const value: unknown = await browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const last = Reflect.get(bridge ?? {}, 'getBoardLastRequest');
    const read = Reflect.get(bridge ?? {}, 'getBoardNotes');
    if (typeof last !== 'function' || typeof read !== 'function') throw new Error('Missing note evidence');
    const boardId = Reflect.get(Reflect.apply(last, bridge, []) ?? {}, 'boardId');
    return Reflect.apply(read, bridge, [boardId]);
  });
  return Schema.decodeUnknownSync(Schema.Array(Schema.Tuple(Schema.UUID, Schema.String)))(value);
}
async function selectAll() {
  await browser.execute(() => {
    const button = document.querySelector('[data-testid="board-note-create"]');
    if (!(button instanceof HTMLElement)) throw new Error('Missing keyboard owner');
    button.focus();
    const mac = /Mac/u.test(navigator.platform);
    button.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'a',
        code: 'KeyA',
        metaKey: mac,
        ctrlKey: !mac,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await $('[data-testid="board-note-edit"]').waitForEnabled();
}
async function openNew(text: string) {
  await $('[data-testid="board-note-create"]').click();
  await $('[data-testid="board-note-editor"]').waitForDisplayed();
  await expect($('[data-testid="board-note-draft"]')).toBeFocused();
  await replaceBoardNoteDraft(text);
}
const requestClose = async (target: 'window' | 'application') =>
  browser.execute((value) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    Reflect.apply(Reflect.get(bridge, 'requestClose'), bridge, [value]);
  }, target);

describe('moodboard note editor', () => {
  beforeEach(async () => {
    await browser.setWindowSize(1440, 1000);
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'setBoardDocuments');
      if (typeof set !== 'function') throw new Error('Missing owned documents');
      Reflect.apply(set, bridge, [[]]);
      const ready = Reflect.get(bridge ?? {}, 'setBoardGestureAnswer');
      if (typeof ready !== 'function') throw new Error('Missing owned viewport availability');
      Reflect.apply(ready, bridge, [0]);
      window.dispatchEvent(new Event('resize'));
    });
    await $('[data-testid="board-refresh"]').click();
    await $('[data-testid="board-create"]').click();
    await $('[data-testid="board-name"]').setValue('Notes du voyage');
    await $('[data-testid="board-save-name"]').click();
    await $('[data-testid="board-toolbar"]').waitForDisplayed();
  });
  it('protects a draft during coalesced native close requests and restores editing after a failed close', async () => {
    await openNew('Brouillon à conserver');
    await requestClose('window');
    await requestClose('application');
    await $('[data-testid="board-note-keep-draft"]').waitForDisplayed();
    await expect($('[data-testid="board-note-keep-draft"]')).toBeFocused();
    await $('[data-testid="board-note-keep-draft"]').click();
    await $('[data-testid="board-note-draft"]').waitForEnabled();
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Brouillon à conserver');
    await requestClose('window');
    await $('[data-testid="board-note-discard"]').click();
    await $('[data-testid="application-close-dialog"]').waitForDisplayed();
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/application-close-pending.png');
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      Reflect.apply(Reflect.get(bridge, 'failClose'), bridge, []);
    });
    await $('[data-testid="application-close-continue"]').waitForDisplayed();
    await browser.saveScreenshot('artifacts/browser/application-close-failed.png');
    await $('[data-testid="application-close-continue"]').click();
    await $('[data-testid="board-note-create"]').waitForEnabled();
    await openNew('Nouvelle note après récupération');
    const decisions = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      return Reflect.apply(Reflect.get(bridge, 'getCloseDecisions'), bridge, []);
    });
    expect(decisions).toEqual([
      { requestId: expect.any(String), approved: false },
      { requestId: expect.any(String), approved: true },
    ]);
  });
  it('creates, edits, undoes and reopens a Unicode note with keyboard focus owned by its editor', async () => {
    const text = '  Été\n中文 🙂 <b>texte brut</b>  ';
    await openNew(text);
    await browser.execute(() => {
      const field = document.activeElement;
      const mac = /Mac/u.test(navigator.platform);
      field?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'z',
          code: 'KeyZ',
          metaKey: mac,
          ctrlKey: !mac,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
    await expect($('[data-testid="board-note-editor"] b')).not.toExist();
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-note-editor-dark.png');
    await $('[data-testid="board-note-save"]').click();
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
    expect(
      await browser.execute(() => Boolean(document.activeElement?.closest('[data-testid="board-toolbar"]'))),
    ).toBe(true);
    expect((await notes()).map((row) => row[1])).toEqual([text]);
    await selectAll();
    await $('[data-testid="board-note-edit"]').click();
    await expect($('[data-testid="board-note-save"]')).toBeDisabled();
    await replaceBoardNoteDraft('Version modifiée');
    await $('[data-testid="board-note-save"]').click();
    await $('[data-testid="board-undo"]').click();
    expect((await notes()).map((row) => row[1])).toEqual([text]);
    await $('[data-testid="board-redo"]').click();
    expect((await notes()).map((row) => row[1])).toEqual(['Version modifiée']);
    const openId = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
    await $('[data-testid="board-close"]').click();
    await $(`[data-testid="${openId}"]`).click();
    await selectAll();
    await $('[data-testid="board-note-edit"]').click();
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Version modifiée');
    await browser.keys('Escape');
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
  });
  it('protects a typed draft from Escape until the user explicitly discards it', async () => {
    await openNew('Brouillon à conserver 🙂');
    await browser.keys('Escape');
    await expect($('[data-testid="board-note-editor"]')).toBeDisplayed();
    await expect($('[data-testid="board-note-keep-draft"]')).toBeFocused();
    await $('[data-testid="board-note-keep-draft"]').click();
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Brouillon à conserver 🙂');
    await expect($('[data-testid="board-note-draft"]')).toBeFocused();
    await $('[data-testid="board-note-cancel"]').click();
    await browser.keys('Escape');
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Brouillon à conserver 🙂');
    await browser.keys('Escape');
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-note-discard-dark.png');
    await $('[data-testid="board-note-discard"]').click();
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
    await expect($('[data-testid="board-note-create"]')).toBeFocused();
    await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
  });
  it('preserves the draft after a revision refusal and reloads only through an explicit action', async () => {
    await openNew('Version enregistrée');
    await $('[data-testid="board-note-save"]').click();
    await selectAll();
    await $('[data-testid="board-note-edit"]').click();
    await replaceBoardNoteDraft('Mon brouillon');
    await noteOutcome('revision');
    await $('[data-testid="board-note-save"]').click();
    await expect($('[data-testid="board-note-error"]')).toHaveText(expect.stringContaining('changé'));
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Mon brouillon');
    expect((await notes()).map((row) => row[1])).toEqual(['Version enregistrée']);
    await $('[data-testid="board-note-reload"]').click();
    await expect($('[data-testid="board-note-draft"]')).toHaveValue('Version enregistrée');
    await expect($('[data-testid="board-note-draft"]')).toBeFocused();
    await expect($('[data-testid="board-note-save"]')).toBeDisabled();
  });
  it('blocks invalid text and confirms a lost reply without adding the note twice', async () => {
    await openNew('🙂'.repeat(2_049));
    await expect($('[data-testid="board-note-draft"]')).toHaveAttribute('aria-invalid', 'true');
    await expect($('[data-testid="board-note-save"]')).toBeDisabled();
    expect(await notes()).toHaveLength(0);
    await replaceBoardNoteDraft('Une seule note');
    await noteOutcome('lostReply');
    await $('[data-testid="board-note-save"]').click();
    await expect($('[data-testid="board-note-retry"]')).toBeDisplayed();
    await expect($('[data-testid="board-note-draft"]')).toBeDisabled();
    expect(await notes()).toHaveLength(1);
    await $('[data-testid="board-note-retry"]').click();
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
    await expect($('[data-testid="board-node-count"]')).toHaveText('1 éléments');
    expect((await notes()).map((row) => row[1])).toEqual(['Une seule note']);
  });
  it('keeps the light editor and its dismissal accessible in a compact window', async () => {
    const openId = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
    await $('[data-testid="board-close"]').click();
    await chooseViewerOption('theme-toggle');
    await browser.setWindowSize(800, 600);
    await $(`[data-testid="${openId}"]`).click();
    await openNew('Brouillon non enregistré');
    const bounds = await browser.execute(() => {
      const editor = document.querySelector('[data-testid="board-note-editor"]');
      const save = document.querySelector('[data-testid="board-note-save"]');
      if (!editor || !save) throw new Error('Missing editor controls');
      const box = editor.getBoundingClientRect();
      const button = save.getBoundingClientRect();
      return {
        left: box.left,
        right: box.right,
        top: box.top,
        bottom: box.bottom,
        buttonVisible: button.top >= 0 && button.bottom <= innerHeight,
        background: getComputedStyle(editor).backgroundColor,
      };
    });
    expect(bounds.left).toBeGreaterThanOrEqual(0);
    expect(bounds.right).toBeLessThanOrEqual(800);
    expect(bounds.top).toBeGreaterThanOrEqual(0);
    expect(bounds.bottom).toBeLessThanOrEqual(600);
    expect(bounds.buttonVisible).toBe(true);
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-note-editor-light-compact.png');
    await browser.keys('Escape');
    await expect($('[data-testid="board-note-keep-draft"]')).toBeFocused();
    await browser.saveScreenshot('artifacts/browser/board-note-discard-light-compact.png');
    await $('[data-testid="board-note-discard"]').click();
    await expect($('[data-testid="board-note-editor"]')).not.toExist();
    await expect($('[data-testid="board-note-create"]')).toBeFocused();
    await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
  });
});
