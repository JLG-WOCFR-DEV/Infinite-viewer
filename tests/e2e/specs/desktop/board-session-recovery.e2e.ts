import { expect } from '@wdio/globals';

type Target = { checkpointId: string; boardId: string; installationId: string };
type Confirmation = { target: Target; capturedSequence: string };

async function fixture() {
  await $('[data-testid="atlas-app"]').waitForDisplayed();
  return browser.tauri.execute(async ({ core }) => {
    const id = crypto.randomUUID();
    const removed = crypto.randomUUID();
    const remaining = crypto.randomUUID();
    const apply = (expectedRevision: number, command: unknown) =>
      core.invoke('library_board_apply', {
        payload: { boardId: id, expectedRevision, operationId: crypto.randomUUID(), command },
      });
    await apply(0, { CreateDocument: { name: 'Session recovery fixture' } });
    await apply(0, {
      EditNodes: {
        mutations: [removed, remaining].map((node, index) => ({
          AddNote: {
            id: node,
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
    const boardContext = { boardId: id, revision: 1 };
    await core.invoke('viewport_set_scene', {
      payload: { boardContext, totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
    });
    await core.invoke('viewport_board_select', { payload: { boardContext, action: { type: 'all' } } });
    const rawTarget = await core.invoke('viewport_e2e_reject_session_after_remove', {
      boardId: id,
      nodeId: removed,
    });
    const checkpointId: unknown = Reflect.get(rawTarget ?? {}, 'checkpointId');
    const boardId: unknown = Reflect.get(rawTarget ?? {}, 'boardId');
    const installationId: unknown = Reflect.get(rawTarget ?? {}, 'installationId');
    if (
      typeof checkpointId !== 'string' ||
      typeof boardId !== 'string' ||
      typeof installationId !== 'string'
    ) {
      throw new Error('Missing retained session identity');
    }
    const target = { checkpointId, boardId, installationId };
    return { id, remaining, target };
  });
}

describe('native standalone session recovery', () => {
  it('coalesces recovery, normalizes the current catalogue, and confirms only the saved capture', async function () {
    this.timeout(45_000);
    const initial = await fixture();
    try {
      const rejected = await browser.tauri.execute(async ({ core }, target) => {
        let retryError: unknown = null;
        let staleError: unknown = null;
        try {
          await core.invoke('viewport_board_session_action', { request: { kind: 'retry', target } });
        } catch (error) {
          retryError = error;
        }
        try {
          await core.invoke('viewport_board_session_action', {
            request: { kind: 'recover', target: { ...target, checkpointId: crypto.randomUUID() } },
          });
        } catch (error) {
          staleError = error;
        }
        return { retryError, staleError, status: await core.invoke('viewport_board_checkpoint_status') };
      }, initial.target);
      expect(rejected.retryError).toBe('recoveryRequired');
      expect(rejected.staleError).toBe('stale');
      expect(Reflect.get(rejected.status ?? {}, 'phase')).toBe('rejected');
      await browser.tauri.execute(async ({ core }, target) => {
        await core.invoke('viewport_e2e_arm_board_write_pause');
        Reflect.set(window, 'sessionRecoverDone', false);
        const request = { kind: 'recover', target };
        const result = Promise.all([
          core.invoke('viewport_board_session_action', { request }),
          core.invoke('viewport_board_session_action', { request }),
        ]).then((outcomes) => {
          Reflect.set(window, 'sessionRecoverDone', true);
          return outcomes;
        });
        Reflect.set(window, 'sessionRecoverResult', result);
      }, initial.target);
      await browser.waitUntil(
        () =>
          browser.tauri.execute(async ({ core }) => {
            const pause = await core.invoke('viewport_e2e_board_write_pause_state');
            return Reflect.get(pause ?? {}, 'reached') === true;
          }),
        { timeout: 5_000, interval: 20 },
      );
      const blocked = await browser.tauri.execute(async ({ core }, target) => {
        let busy: unknown = null;
        try {
          await core.invoke('viewport_board_session_action', { request: { kind: 'retry', target } });
        } catch (error) {
          busy = error;
        }
        return { busy, done: Reflect.get(window, 'sessionRecoverDone') };
      }, initial.target);
      expect(blocked.busy).toBe('busy');
      expect(blocked.done).toBe(false);
      const saved = await browser.tauri.execute(async ({ core }, boardId) => {
        await core.invoke('viewport_e2e_release_board_write_pause');
        const results: Confirmation[] = await Reflect.get(window, 'sessionRecoverResult');
        const publication = await core.invoke('viewport_board_camera_publication');
        const document = await core.invoke('library_board_read', { boardId });
        const revision = Reflect.get(document ?? {}, 'revision');
        const selection = await core.invoke('viewport_board_select', {
          payload: { boardContext: { boardId, revision }, action: { type: 'read' } },
        });
        const repeated = await core.invoke('viewport_board_session_action', {
          request: { kind: 'retry', target: results[0]?.target },
        });
        const identity = { boardId, installationId: results[0]?.target.installationId };
        const refreshed = await core.invoke('viewport_board_session_refresh', { identity });
        let staleRefresh: unknown = null;
        try {
          await core.invoke('viewport_board_session_refresh', {
            identity: { ...identity, installationId: crypto.randomUUID() },
          });
        } catch (error) {
          staleRefresh = error;
        }
        return {
          refreshed,
          staleRefresh,
          results,
          publication,
          repeated,
          selection,
          status: await core.invoke('viewport_board_checkpoint_status'),
          pause: await core.invoke('viewport_e2e_board_write_pause_state'),
        };
      }, initial.id);
      expect(saved.results).toHaveLength(2);
      expect(Reflect.get(Reflect.get(saved.publication ?? {}, 'selection') ?? {}, 'selectedCount')).toBe(1);
      expect(saved.results[0]).toEqual(saved.results[1]);
      expect(saved.repeated).toEqual(saved.results[0]);
      expect(saved.results[0]?.target.checkpointId).not.toBe(initial.target.checkpointId);
      expect(saved.results[0]?.target.installationId).toBe(initial.target.installationId);
      expect(saved.results[0]?.capturedSequence).toMatch(/^\d+$/u);
      expect(Reflect.get(saved.status ?? {}, 'phase')).toBe('confirmed');
      expect(Reflect.get(saved.status ?? {}, 'rejected')).toBe(null);
      expect(Reflect.get(saved.selection ?? {}, 'selectedCount')).toBe(1);
      expect(Reflect.get(saved.selection ?? {}, 'activeNodeId')).toBe(initial.remaining);
      expect(Reflect.get(saved.refreshed ?? {}, 'selection')).toEqual(saved.selection);
      expect(Reflect.get(Reflect.get(saved.refreshed ?? {}, 'status') ?? {}, 'state')).toBe('saved');
      expect(saved.staleRefresh).toBe('stale');
      expect(Reflect.get(saved.pause ?? {}, 'timedOut')).toBe(false);
    } finally {
      await browser.tauri.execute(async ({ core }, boardId) => {
        await core.invoke('viewport_e2e_release_board_write_pause');
        await Promise.allSettled([Reflect.get(window, 'sessionRecoverResult')]);
        Reflect.deleteProperty(window, 'sessionRecoverResult');
        Reflect.deleteProperty(window, 'sessionRecoverDone');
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
      }, initial.id);
    }
  });
});
