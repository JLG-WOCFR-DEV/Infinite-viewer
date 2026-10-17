import { NoteTextNoticeSchema } from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { showBalancedChrome } from '../../viewer-ui-support';

const TextStateSchema = Schema.Struct({
  desiredTiles: Schema.Number,
  readyTiles: Schema.Number,
  inflightTiles: Schema.Number,
  heldTiles: Schema.Number,
  failedTiles: Schema.Number,
  missingGlyphTiles: Schema.Number,
});
async function textState() {
  const value = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
  return {
    boardId: Reflect.get(value ?? {}, 'boardId'),
    loading: Reflect.get(value ?? {}, 'loading'),
    text: Schema.decodeUnknownSync(Schema.UndefinedOr(TextStateSchema))(Reflect.get(value ?? {}, 'noteText')),
  };
}
async function open(boardId: string, hasText: boolean) {
  await $(`[data-testid="board-open-${boardId}"]`).click();
  await $('[data-testid="board-toolbar"]').waitForDisplayed();
  await browser.waitUntil(
    async () => {
      const state = await textState();
      const desired = Number(state.text?.['desiredTiles']);
      return (
        state.boardId === boardId &&
        state.loading === false &&
        (hasText ? desired > 0 : desired === 0) &&
        state.text?.['readyTiles'] === desired &&
        state.text?.['inflightTiles'] === 0 &&
        state.text?.['heldTiles'] === 0
      );
    },
    { timeout: 15000, interval: 50, timeoutMsg: 'Native note text did not settle' },
  );
  const status = Schema.decodeUnknownSync(NoteTextNoticeSchema)(
    await browser.tauri.execute(({ core }) => core.invoke('viewport_board_text_status')),
  );
  expect(status.boardId).toBe(boardId);
  expect(status.notice).toBe('clear');
  await expect($('[data-testid="board-note-text-notice"]')).not.toExist();
}

describe('native note text pipeline', function () {
  this.timeout(60000);
  it('rasterizes canonical notes and clears the working set across document switches', async () => {
    // Pipeline admission is observed here; headless GPU readback independently checks glyph pixels.
    // A native window capture remains necessary to qualify visible composition on each OS.
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    const ids = await browser.tauri.execute(async ({ core }) => {
      const text = crypto.randomUUID();
      const empty = crypto.randomUUID();
      const apply = (boardId: string, expectedRevision: number, command: unknown) =>
        core.invoke('library_board_apply', {
          payload: { boardId, expectedRevision, operationId: crypto.randomUUID(), command },
        });
      await apply(text, 0, { CreateDocument: { name: 'Native text fixture' } });
      await apply(text, 0, {
        EditNodes: {
          mutations: [
            {
              AddNote: {
                id: crypto.randomUUID(),
                text: 'Bonjour — été\nTexte natif',
                parent: null,
                transform: {
                  rect: { x: -160, y: -90, width: 320, height: 180 },
                  rotation_degrees: 15,
                  crop: null,
                },
              },
            },
          ],
        },
      });
      await apply(empty, 0, { CreateDocument: { name: 'Empty text fixture' } });
      return { text, empty };
    });
    try {
      await $('[data-testid="board-refresh"]').click();
      await open(ids.text, true);
      const first = await textState();
      expect(Number(first.text?.['desiredTiles'])).toBeLessThanOrEqual(4096);
      expect(first.text?.['failedTiles']).toBe(0);
      expect(first.text?.['missingGlyphTiles']).toBe(0);
      await open(ids.empty, false);
      await open(ids.text, true);
    } finally {
      await browser.tauri.execute(async ({ core }, boards) => {
        await core.invoke('viewport_set_scene', {
          payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
        });
        for (const boardId of [boards.text, boards.empty]) {
          // oxlint-disable-next-line eslint/no-await-in-loop -- Read and delete each owned fixture in revision order.
          const doc = await core.invoke('library_board_read', { boardId });
          // oxlint-disable-next-line eslint/no-await-in-loop -- Each deletion uses the revision just read.
          await core.invoke('library_board_apply', {
            payload: {
              boardId,
              expectedRevision: Reflect.get(doc ?? {}, 'revision'),
              operationId: crypto.randomUUID(),
              command: { SetDeleted: { deleted: true } },
            },
          });
        }
      }, ids);
    }
  });
});
