import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native document scene ordering', () => {
  it('keeps a newer document request when an older departure finishes saving late', async function () {
    this.timeout(30_000);
    let boardId = '';
    try {
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('Scene ordering fixture');
      await $('[data-testid="board-save-name"]').click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      await browser.waitUntil(
        async () => {
          const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
          boardId = String(Reflect.get(state ?? {}, 'boardId') ?? '');
          return boardId !== '' && Reflect.get(state ?? {}, 'loading') === false;
        },
        { timeout: 10_000, interval: 50 },
      );

      await browser.tauri.execute(async ({ core }) => {
        await core.invoke('viewport_e2e_arm_scene_pause');
        const outgoing = core
          .invoke('viewport_set_scene', {
            payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
          })
          .then(
            () => ({ accepted: true }),
            (error: unknown) => ({ accepted: false, error: String(error) }),
          );
        Reflect.set(window, 'sceneOrderingOutgoing', outgoing);
      });
      await browser.waitUntil(
        () =>
          browser.tauri.execute(
            async ({ core }) => (await core.invoke('viewport_e2e_scene_pause_reached')) === true,
          ),
        { timeout: 5_000, interval: 20, timeoutMsg: 'Outgoing scene did not reach its bookmark boundary' },
      );
      const outgoing = await browser.tauri.execute(async ({ core }) => {
        const current = await core.invoke('viewport_board_snapshot');
        await core.invoke('viewport_set_scene', {
          payload: {
            boardContext: {
              boardId: Reflect.get(current ?? {}, 'boardId'),
              revision: Reflect.get(current ?? {}, 'revision'),
            },
            totalAssets: 0,
            windowOffset: 0,
            windowLimit: 0,
            assets: [],
          },
        });
        await core.invoke('viewport_e2e_release_scene_pause');
        const outcome = await Reflect.get(window, 'sceneOrderingOutgoing');
        Reflect.deleteProperty(window, 'sceneOrderingOutgoing');
        return outcome;
      });
      expect(Reflect.get(outgoing ?? {}, 'accepted')).toBe(false);
      const final = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(Reflect.get(final ?? {}, 'boardId')).toBe(boardId);
      await expect($('[data-testid="board-toolbar"]')).toBeDisplayed();
    } finally {
      await browser.tauri.execute(async ({ core }, id) => {
        await core.invoke('viewport_e2e_release_scene_pause');
        await Reflect.get(window, 'sceneOrderingOutgoing');
        Reflect.deleteProperty(window, 'sceneOrderingOutgoing');
        if (!id) return;
        const current = await core.invoke('library_board_read', { boardId: id });
        await core.invoke('library_board_apply', {
          payload: {
            boardId: id,
            expectedRevision: Reflect.get(current ?? {}, 'revision'),
            operationId: crypto.randomUUID(),
            command: { SetDeleted: { deleted: true } },
          },
        });
      }, boardId);
    }
  });
});
