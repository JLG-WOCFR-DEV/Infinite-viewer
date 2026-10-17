import { expect } from '@wdio/globals';

async function fixture() {
  await $('[data-testid="atlas-app"]').waitForDisplayed();
  return browser.tauri.execute(async ({ core }) => {
    const id = crypto.randomUUID();
    const apply = (expectedRevision: number, command: unknown) =>
      core.invoke('library_board_apply', {
        payload: { boardId: id, expectedRevision, operationId: crypto.randomUUID(), command },
      });
    await apply(0, { CreateDocument: { name: 'Departure fixture' } });
    await apply(0, {
      EditNodes: {
        mutations: [
          {
            AddNote: {
              id: crypto.randomUUID(),
              text: 'Synthetic note',
              parent: null,
              transform: { rect: { x: 0, y: 0, width: 100, height: 80 }, rotation_degrees: 0, crop: null },
            },
          },
        ],
      },
    });
    const boardContext = { boardId: id, revision: 1 };
    await core.invoke('viewport_set_scene', {
      payload: { boardContext, totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
    });
    await core.invoke('viewport_board_select', { payload: { boardContext, action: { type: 'all' } } });
    const context = await core.invoke('viewport_board_gesture_context', { boardContext });
    return { id, context };
  });
}

async function cleanup(id: string) {
  await browser.tauri.execute(async ({ core }, boardId) => {
    await core.invoke('viewport_e2e_release_board_write_pause');
    await Promise.allSettled([Reflect.get(window, 'departureScale'), Reflect.get(window, 'departureLeave')]);
    Reflect.deleteProperty(window, 'departureScale');
    Reflect.deleteProperty(window, 'departureLeave');
    Reflect.deleteProperty(window, 'departureScaleDone');
    Reflect.deleteProperty(window, 'departureLeaveDone');
    await core.invoke('viewport_board_leave', { boardId });
    const document = await core.invoke('library_board_read', { boardId });
    await core.invoke('library_board_apply', {
      payload: {
        boardId,
        expectedRevision: Reflect.get(document ?? {}, 'revision'),
        operationId: crypto.randomUUID(),
        command: { SetDeleted: { deleted: true } },
      },
    });
  }, id);
}

describe('native document departure admission', () => {
  it('drains an accepted transform before retiring its scope and rejects later input', async function () {
    this.timeout(30_000);
    const initial = await fixture();
    try {
      await browser.tauri.execute(async ({ core }, context) => {
        await core.invoke('viewport_e2e_arm_board_write_pause');
        Reflect.set(window, 'departureScaleDone', false);
        const scale = core
          .invoke('viewport_board_scale_selected', {
            payload: { context, interactionId: crypto.randomUUID(), direction: 'grow' },
          })
          .then((result: unknown) => {
            Reflect.set(window, 'departureScaleDone', true);
            return result;
          });
        Reflect.set(window, 'departureScale', scale);
      }, initial.context);
      await browser.waitUntil(
        () =>
          browser.tauri.execute(async ({ core }) => {
            const state = await core.invoke('viewport_e2e_board_write_pause_state');
            return Reflect.get(state ?? {}, 'reached') === true;
          }),
        { timeout: 5_000, interval: 20 },
      );
      await browser.tauri.execute(({ core }, boardId) => {
        Reflect.set(window, 'departureLeaveDone', false);
        Reflect.set(
          window,
          'departureLeave',
          core.invoke('viewport_board_leave', { boardId }).then(() => {
            Reflect.set(window, 'departureLeaveDone', true);
          }),
        );
      }, initial.id);
      await browser.waitUntil(
        () =>
          browser.tauri.execute(async ({ core }) => {
            try {
              await core.invoke('viewport_apply_input', { batch: { events: [] } });
              return false;
            } catch (error: unknown) {
              return String(error).includes('native document departure is in progress');
            }
          }),
        { timeout: 2_000, interval: 20 },
      );
      const pending = await browser.tauri.execute(
        async ({ core }, boardId) => ({
          scaleDone: Reflect.get(window, 'departureScaleDone'),
          leaveDone: Reflect.get(window, 'departureLeaveDone'),
          context: await core.invoke('viewport_board_gesture_context', {
            boardContext: { boardId, revision: 1 },
          }),
        }),
        initial.id,
      );
      expect(pending.scaleDone).toBe(false);
      expect(pending.leaveDone).toBe(false);
      expect(pending.context).toEqual(initial.context);
      const result = await browser.tauri.execute(async ({ core }, boardId) => {
        await core.invoke('viewport_e2e_release_board_write_pause');
        await Reflect.get(window, 'departureScale');
        await Reflect.get(window, 'departureLeave');
        return {
          document: await core.invoke('library_board_read', { boardId }),
          pause: await core.invoke('viewport_e2e_board_write_pause_state'),
        };
      }, initial.id);
      expect(Reflect.get(result.document ?? {}, 'undoCount')).toBe(2);
      expect(Reflect.get(result.pause ?? {}, 'timedOut')).toBe(false);
    } finally {
      await cleanup(initial.id);
    }
  });

  it('reconciles the retained transform after a lost status without committing it twice', async function () {
    this.timeout(30_000);
    const initial = await fixture();
    try {
      const result = await browser.tauri.execute(async ({ core }, fixtureState) => {
        await core.invoke('viewport_e2e_arm_board_commit_failure', { stage: 'status' });
        let failed = false;
        try {
          await core.invoke('viewport_board_scale_selected', {
            payload: { context: fixtureState.context, interactionId: crypto.randomUUID(), direction: 'grow' },
          });
        } catch {
          failed = true;
        }
        const before = await core.invoke('library_board_read', { boardId: fixtureState.id });
        await core.invoke('viewport_board_leave', { boardId: fixtureState.id });
        const after = await core.invoke('library_board_read', { boardId: fixtureState.id });
        return { failed, before, after };
      }, initial);
      expect(result.failed).toBe(true);
      expect(Reflect.get(result.before ?? {}, 'undoCount')).toBe(2);
      expect(Reflect.get(result.after ?? {}, 'undoCount')).toBe(2);
      expect(Reflect.get(result.after ?? {}, 'revision')).toBe(Reflect.get(result.before ?? {}, 'revision'));
      expect(Reflect.get(result.after ?? {}, 'redoCount')).toBe(0);
    } finally {
      await cleanup(initial.id);
    }
  });
});
