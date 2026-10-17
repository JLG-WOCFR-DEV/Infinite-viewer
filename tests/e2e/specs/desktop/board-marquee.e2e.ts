import {
  BoardDocumentStatusSchema,
  BoardGestureContextSchema,
  BoardGestureResultSchema,
  type BoardGestureAction,
  type BoardGestureContext,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { showBalancedChrome } from '../../viewer-ui-support';

async function status(boardId: string) {
  return Schema.decodeUnknownSync(BoardDocumentStatusSchema)(
    await browser.tauri.execute(
      ({ core }, id) => core.invoke('library_board_read', { boardId: id }),
      boardId,
    ),
  );
}
async function snapshot() {
  return browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
}
async function settled(boardId: string) {
  await browser.waitUntil(
    async () => {
      const value = await snapshot();
      return (
        Reflect.get(value ?? {}, 'boardId') === boardId &&
        Reflect.get(value ?? {}, 'loading') === false &&
        Reflect.get(value ?? {}, 'animating') === false &&
        Reflect.get(value ?? {}, 'error') === false
      );
    },
    { timeout: 15000, interval: 50 },
  );
}
async function points() {
  return browser.tauri.execute(async ({ core }) => {
    const camera = await core.invoke('viewport_replay_input', { batch: { events: [] } });
    const center = Reflect.get(camera ?? {}, 'worldCenter');
    if (!Array.isArray(center)) throw new Error('Missing native camera');
    const zoom = 2 ** Number(Reflect.get(camera ?? {}, 'log2Zoom'));
    const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
    if (!(surface instanceof HTMLElement)) throw new Error('Missing native pointer surface');
    const rect = surface.getBoundingClientRect();
    const point = (x: number, y: number) => ({
      x: rect.width / 2 + (x - Number(center[0])) * zoom,
      y: rect.height / 2 + (y - Number(center[1])) * zoom,
    });
    const corner = point(0, 0);
    return { start: { x: corner.x - 12, y: corner.y - 12 }, half: point(310, 960), all: point(640, 960) };
  });
}
async function pointer(
  mode: 'replace' | 'add' | 'toggle',
  extent: 'half' | 'all',
  phase: 'start' | 'end' | 'escape',
) {
  const geometry = await points();
  await browser.execute(
    (input) => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing native pointer surface');
      const rect = surface.getBoundingClientRect();
      const dispatch = (type: string, point: { x: number; y: number }) =>
        surface.dispatchEvent(
          new PointerEvent(type, {
            bubbles: true,
            cancelable: true,
            pointerId: 71,
            button: 0,
            buttons: type === 'pointerup' ? 0 : 1,
            clientX: rect.left + point.x,
            clientY: rect.top + point.y,
            shiftKey: input.mode === 'add',
            ctrlKey: input.mode === 'toggle',
          }),
        );
      if (input.phase === 'start') {
        dispatch('pointerdown', input.geometry.start);
        dispatch('pointermove', input.geometry[input.extent]);
      } else {
        if (input.phase === 'escape')
          surface.dispatchEvent(
            new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
          );
        dispatch('pointerup', input.geometry[input.extent]);
        surface.click();
      }
    },
    { mode, extent, phase, geometry },
  );
}
async function visible(expected: boolean) {
  await browser.waitUntil(async () => Reflect.get((await snapshot()) ?? {}, 'marqueeVisible') === expected, {
    timeout: 15000,
    interval: 50,
    timeoutMsg: 'Native marquee visibility did not settle',
  });
}
async function gesture(context: BoardGestureContext, interactionId: string, action: BoardGestureAction) {
  return Schema.decodeUnknownSync(BoardGestureResultSchema)(
    await browser.tauri.execute(({ core }, payload) => core.invoke('viewport_board_gesture', { payload }), {
      context,
      interactionId,
      action,
    }),
  );
}

describe('native whole-document marquee', function () {
  this.timeout(120000);
  it('selects 1536 canonical notes through the native gesture, cancels, and replays a lost answer once', async () => {
    // Notes isolate selection/residency from media decoding; this is not detailed note-rendering acceptance.
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await expect($('[data-testid="library-total"]')).toHaveText('0');
    const boardId = await browser.tauri.execute(async ({ core }) => {
      const id = crypto.randomUUID();
      const apply = (expectedRevision: number, command: unknown) =>
        core.invoke('library_board_apply', {
          payload: { boardId: id, expectedRevision, operationId: crypto.randomUUID(), command },
        });
      await apply(0, { CreateDocument: { name: 'Marquee native fixture' } });
      for (let batch = 0; batch < 6; batch += 1) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Respect the production 256-mutation limit and sequential document revisions.
        await apply(batch, {
          EditNodes: {
            mutations: Array.from({ length: 256 }, (_, offset) => ({
              AddNote: {
                id: crypto.randomUUID(),
                text: 'Synthetic note',
                parent: null,
                transform: {
                  rect: {
                    x: (offset % 32) * 20,
                    y: Math.floor((batch * 256 + offset) / 32) * 20,
                    width: 10,
                    height: 10,
                  },
                  rotation_degrees: 0,
                  crop: null,
                },
              },
            })),
          },
        });
      }
      return id;
    });
    try {
      await $('[data-testid="board-refresh"]').click();
      await $(`[data-testid="board-open-${boardId}"]`).click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      await settled(boardId);
      const before = await status(boardId);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              target: { type: 'all' },
            },
          }),
        before,
      );
      await settled(boardId);
      expect(Number(Reflect.get((await snapshot()) ?? {}, 'residentNodes'))).toBeLessThan(1536);
      expect(Reflect.get((await snapshot()) ?? {}, 'marqueeSupported')).toBe(true);
      const select = async (mode: 'replace' | 'add' | 'toggle', extent: 'half' | 'all', count: number) => {
        await pointer(mode, extent, 'start');
        await visible(true);
        await pointer(mode, extent, 'end');
        await visible(false);
        await expect($('[data-testid="board-toolbar"]')).toHaveText(
          expect.stringContaining(`${count} sélectionnés`),
        );
        expect(await status(boardId)).toEqual(before);
      };
      await select('replace', 'half', 768);
      await select('add', 'all', 1536);
      await select('toggle', 'half', 768);
      await pointer('replace', 'all', 'start');
      await visible(true);
      await pointer('replace', 'all', 'escape');
      await visible(false);
      await expect($('[data-testid="board-toolbar"]')).toHaveText(
        expect.stringContaining('768 sélectionnés'),
      );

      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_e2e_arm_board_commit_failure', { stage: 'marqueePresentation' }),
      );
      await pointer('toggle', 'half', 'start');
      await visible(true);
      await pointer('toggle', 'half', 'end');
      await $('[data-testid="board-retry"]').waitForDisplayed();
      await $('[data-testid="board-retry"]').click();
      await $('[data-testid="board-retry"]').waitForExist({ reverse: true });
      await expect($('[data-testid="board-toolbar"]')).toHaveText(
        expect.stringContaining('1536 sélectionnés'),
      );
      expect(await status(boardId)).toEqual(before);

      const context = Schema.decodeUnknownSync(BoardGestureContextSchema)(
        await browser.tauri.execute(
          ({ core }, input) =>
            core.invoke('viewport_board_gesture_context', {
              boardContext: { boardId: input.boardId, revision: input.revision },
            }),
          before,
        ),
      );
      const geometry = await points();
      const interactionId = crypto.randomUUID();
      await gesture(context, interactionId, {
        type: 'begin',
        ...geometry.start,
        pan: false,
        selectionMode: 'toggle',
      });
      await gesture(context, interactionId, { type: 'update', ...geometry.half, dtMs: 16 });
      const end = await gesture(context, interactionId, { type: 'end' });
      expect(end.selection?.selectedCount).toBe(768);
      expect(await gesture(context, interactionId, { type: 'end' })).toEqual(end);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_select', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              action: { type: 'clear' },
            },
          }),
        before,
      );
      await expect(gesture(context, interactionId, { type: 'end' })).rejects.toThrow();
      await expect(
        gesture({ ...context, scopeGeneration: context.scopeGeneration + 1 }, crypto.randomUUID(), {
          type: 'begin',
          ...geometry.start,
          pan: false,
        }),
      ).rejects.toThrow();
      const cancelled = crypto.randomUUID();
      await gesture(context, cancelled, { type: 'begin', ...geometry.start, pan: false });
      await gesture(context, cancelled, { type: 'update', ...geometry.all, dtMs: 16 });
      await gesture(context, cancelled, { type: 'cancel' });
      expect((await gesture(context, cancelled, { type: 'end' })).selection).toBeUndefined();
      await visible(false);
      expect(await status(boardId)).toEqual(before);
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
