import { replaceBoardNoteDraft } from '../../board-note-editor-support';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { BoardDocumentStatusSchema, BoardNoteSnapshotSchema } from '@infinite-viewer/contracts';
import { showBalancedChrome } from '../../viewer-ui-support';

async function selectOnlyNote() {
  await browser.execute(() => {
    const owner = document.querySelector('[data-testid="board-note-create"]');
    if (!(owner instanceof HTMLElement)) throw new Error('Missing note keyboard owner');
    owner.focus();
    const mac = /Mac/u.test(navigator.platform);
    owner.dispatchEvent(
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
async function readNote(boardId: string, nodeId: string) {
  const doc = Schema.decodeUnknownSync(BoardDocumentStatusSchema)(
    await browser.tauri.execute(
      ({ core }, id) => core.invoke('library_board_read', { boardId: id }),
      boardId,
    ),
  );
  const note = Schema.decodeUnknownSync(BoardNoteSnapshotSchema)(
    await browser.tauri.execute(({ core }, request) => core.invoke('library_board_note_read', request), {
      boardId,
      revision: doc.revision,
      nodeId,
    }),
  );
  expect(doc.nodeCount).toBe(1);
  return note.text;
}
describe('native note editor', function () {
  this.timeout(90000);
  it('persists UI-created text through edit, undo, redo and document reopen', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await $('[data-testid="board-create"]').click();
    await $('[data-testid="board-name"]').setValue('Native note editor fixture');
    await $('[data-testid="board-save-name"]').click();
    await $('[data-testid="board-toolbar"]').waitForDisplayed();
    const opener = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
    if (!opener) throw new Error('Missing created moodboard identity');
    const boardId = opener.replace('board-open-', '');
    try {
      await $('[data-testid="board-note-create"]').waitForEnabled();
      await $('[data-testid="board-note-create"]').click();
      await $('[data-testid="board-note-draft"]').waitForDisplayed();
      await expect($('[data-testid="board-note-draft"]')).toBeFocused();
      await replaceBoardNoteDraft('  Été\nTexte natif  ');
      await $('[data-testid="board-note-save"]').click();
      await expect($('[data-testid="board-note-editor"]')).not.toExist();
      await selectOnlyNote();
      const selection = await browser.tauri.execute(async ({ core }, id) => {
        const doc = await core.invoke('library_board_read', { boardId: id });
        return core.invoke('viewport_board_select', {
          payload: {
            boardContext: { boardId: id, revision: Reflect.get(doc ?? {}, 'revision') },
            action: { type: 'read' },
          },
        });
      }, boardId);
      const nodeId = Schema.decodeUnknownSync(Schema.UUID)(Reflect.get(selection ?? {}, 'activeNodeId'));
      expect(await readNote(boardId, nodeId)).toBe('  Été\nTexte natif  ');
      await $('[data-testid="board-note-edit"]').click();
      await replaceBoardNoteDraft('');
      await $('[data-testid="board-note-save"]').click();
      await expect($('[data-testid="board-note-editor"]')).not.toExist();
      expect(await readNote(boardId, nodeId)).toBe('');
      await $('[data-testid="board-undo"]').click();
      await expect($('[data-testid="board-redo"]')).toBeEnabled();
      expect(await readNote(boardId, nodeId)).toBe('  Été\nTexte natif  ');
      await $('[data-testid="board-redo"]').click();
      await expect($('[data-testid="board-redo"]')).toBeDisabled();
      expect(await readNote(boardId, nodeId)).toBe('');
      await $('[data-testid="board-close"]').click();
      await $(`[data-testid="${opener}"]`).click();
      await selectOnlyNote();
      await $('[data-testid="board-note-edit"]').click();
      await expect($('[data-testid="board-note-draft"]')).toHaveValue('');
      await expect($('[data-testid="board-note-save"]')).toBeDisabled();
      await browser.keys('Escape');
      await expect($('[data-testid="board-note-editor"]')).not.toExist();
      await $('[data-testid="board-note-edit"]').click();
      await replaceBoardNoteDraft('Brouillon natif à conserver');
      await browser.keys('Escape');
      await expect($('[data-testid="board-note-keep-draft"]')).toBeFocused();
      await $('[data-testid="board-note-keep-draft"]').click();
      await expect($('[data-testid="board-note-draft"]')).toHaveValue('Brouillon natif à conserver');
      await expect($('[data-testid="board-note-draft"]')).toBeFocused();
      await $('[data-testid="board-note-cancel"]').click();
      await $('[data-testid="board-note-discard"]').click();
      await expect($('[data-testid="board-note-editor"]')).not.toExist();
      expect(await readNote(boardId, nodeId)).toBe('');
    } finally {
      await browser.tauri.execute(async ({ core }, id) => {
        await core.invoke('viewport_set_scene', {
          payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
        });
        const doc = await core.invoke('library_board_read', { boardId: id });
        await core.invoke('library_board_apply', {
          payload: {
            boardId: id,
            expectedRevision: Reflect.get(doc ?? {}, 'revision'),
            operationId: crypto.randomUUID(),
            command: { SetDeleted: { deleted: true } },
          },
        });
      }, boardId);
    }
  });
});
