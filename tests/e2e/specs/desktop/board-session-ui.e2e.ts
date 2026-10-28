import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native moodboard session chrome', () => {
  it('recovers through the visible action and refreshes the normalized selection', async function () {
    this.timeout(60_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    const fixture = await browser.tauri.execute(async ({ core }) => {
      const boardId = crypto.randomUUID();
      const removed = crypto.randomUUID();
      const remaining = crypto.randomUUID();
      const apply = (command: unknown) =>
        core.invoke('library_board_apply', {
          payload: { boardId, expectedRevision: 0, operationId: crypto.randomUUID(), command },
        });
      await apply({ CreateDocument: { name: 'Session UI fixture' } });
      await apply({
        EditNodes: {
          mutations: [removed, remaining].map((id, index) => ({
            AddNote: {
              id,
              text: 'Synthetic session note',
              parent: null,
              transform: {
                rect: { x: index * 120, y: 0, width: 100, height: 80 },
                rotation_degrees: 0,
                crop: null,
              },
            },
          })),
        },
      });
      return { boardId, removed, remaining };
    });
    try {
      await $('[data-testid="board-refresh"]').click();
      await $('[data-testid="board-create"]').waitForEnabled();
      await $(`[data-testid="board-open-${fixture.boardId}"]`).click();
      await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments');
      await expect($('[data-testid="board-session-label"]')).toHaveText('Vue enregistrée');
      await browser.execute(() => {
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing board keyboard surface');
        surface.focus();
        surface.dispatchEvent(
          new KeyboardEvent('keydown', { key: 'a', code: 'KeyA', metaKey: true, bubbles: true }),
        );
      });
      await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 2 sélectionnés');
      await browser.tauri.execute(
        ({ core }, value) =>
          core.invoke('viewport_e2e_reject_session_after_remove', {
            boardId: value.boardId,
            nodeId: value.removed,
          }),
        fixture,
      );
      await expect($('[data-testid="board-session-label"]')).toHaveText('Vue à récupérer');
      await browser.tauri.execute(({ core }) => core.invoke('viewport_e2e_arm_board_write_pause'));
      await $('[data-testid="board-session-action"]').click();
      await browser.waitUntil(
        () =>
          browser.tauri.execute(async ({ core }) => {
            const state = await core.invoke('viewport_e2e_board_write_pause_state');
            return Reflect.get(state ?? {}, 'reached') === true;
          }),
        { timeout: 5_000, interval: 20 },
      );
      await expect($('[data-testid="board-session-label"]')).toHaveText('Enregistrement de la vue…');
      await expect($('[data-testid="board-session-detail"]')).toHaveText('Sauvegarde refusée.');
      await expect($('[data-testid="board-session-action"]')).not.toBeEnabled();
      await browser.tauri.execute(({ core }) => core.invoke('viewport_e2e_release_board_write_pause'));
      await expect($('[data-testid="board-session-label"]')).toHaveText('Vue enregistrée');
      await expect($('[data-testid="board-node-count"]')).toHaveText('1 éléments · 1 sélectionné');
      await expect($('[data-testid="board-session-action"]')).not.toExist();
      await expect($('[data-testid="board-session-refresh"]')).not.toExist();
      await expect($('[data-testid="board-session-status"]')).toBeFocused();
      const result = await browser.tauri.execute(async ({ core }) => {
        const status = await core.invoke('viewport_board_session_status');
        const current = Reflect.get(status ?? {}, 'current');
        const identity = {
          boardId: Reflect.get(current ?? {}, 'boardId'),
          installationId: Reflect.get(current ?? {}, 'installationId'),
        };
        const refresh = await core.invoke('viewport_board_session_refresh', { identity });
        return {
          selected: Reflect.get(refresh ?? {}, 'selection'),
          pause: await core.invoke('viewport_e2e_board_write_pause_state'),
        };
      });
      expect(Reflect.get(result.selected ?? {}, 'selectedCount')).toBe(1);
      expect(Reflect.get(result.selected ?? {}, 'activeNodeId')).toBe(fixture.remaining);
      expect(Reflect.get(result.pause ?? {}, 'timedOut')).toBe(false);
    } finally {
      await browser.tauri.execute(async ({ core }, boardId) => {
        await core.invoke('viewport_e2e_release_board_write_pause');
        await core.invoke('viewport_board_leave', { boardId });
      }, fixture.boardId);
    }
  });
});
