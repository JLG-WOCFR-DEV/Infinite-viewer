import { expect } from '@wdio/globals';
import { copyFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { showBalancedChrome } from '../../viewer-ui-support';
async function settled() {
  await browser.waitUntil(
    async () => {
      const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      return (
        Reflect.get(state ?? {}, 'loading') === false &&
        Reflect.get(state ?? {}, 'animating') === false &&
        Reflect.get(state ?? {}, 'residentImages') === 1 &&
        Reflect.get(state ?? {}, 'error') === false
      );
    },
    { timeout: 15000, interval: 50 },
  );
}
describe('native moodboard direct manipulation', () => {
  it('moves a real occurrence through pointer transport, undoes/redoes, cancels, and rejects a stale scope', async function () {
    this.timeout(120000);
    const dir = await mkdtemp(join(tmpdir(), 'iv-board-drag-'));
    let id = '';
    let roots: string[] = [];
    try {
      await copyFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
        join(dir, 'fixture.png'),
      );
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      await showBalancedChrome();
      await browser.tauri.execute(
        ({ core }, path) => core.invoke('library_e2e_drop_paths', { paths: [path] }),
        dir,
      );
      await expect($('[data-testid="library-total"]')).toHaveText('1');
      await browser.waitUntil(
        () =>
          browser.execute(() => {
            const bridge = Reflect.get(window, 'infiniteViewerE2E');
            const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
            const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
            if (typeof get !== 'function' || typeof select !== 'function') return false;
            const rows: unknown = Reflect.apply(get, bridge, []);
            if (!Array.isArray(rows) || rows.length !== 1) return false;
            Reflect.apply(select, bridge, [[Reflect.get(rows[0] ?? {}, 'locationKey')]]);
            return true;
          }),
        { timeout: 10000, interval: 50 },
      );
      const chosen = await browser.tauri.execute(({ core }) => core.invoke('library_list_chosen_sources'));
      if (!Array.isArray(chosen)) throw new Error('Missing owned source');
      roots = chosen.map((r) => String(Reflect.get(r ?? {}, 'rootId')));
      await $('[data-testid="board-create"]').click();
      await $('[data-testid="board-name"]').setValue('Drag fixture');
      await $('[data-testid="board-save-name"]').click();
      await $('[data-testid="board-toolbar"]').waitForDisplayed();
      const button = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
      if (!button) throw new Error('Missing created board');
      id = button.slice('board-open-'.length);
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      await $(`[data-testid="board-add-${id}"]`).waitForEnabled();
      await $(`[data-testid="board-add-${id}"]`).click();
      await expect($('[data-testid="board-node-count"]')).toHaveText('1 éléments');
      await settled();
      const initial = await browser.tauri.execute(async ({ core }, boardId) => {
        const doc = await core.invoke('library_board_read', { boardId });
        const context = { boardId, revision: Reflect.get(doc ?? {}, 'revision') };
        await core.invoke('viewport_board_fit', {
          payload: { boardContext: context, target: { type: 'all' } },
        });
        return {
          revision: Reflect.get(doc ?? {}, 'revision'),
          undo: Reflect.get(doc ?? {}, 'undoCount'),
          bounds: null,
        };
      }, id);
      await settled();
      const initialCenter = await browser.tauri.execute(async ({ core }) =>
        Reflect.get(
          (await core.invoke('viewport_replay_input', { batch: { events: [] } })) ?? {},
          'worldCenter',
        ),
      );
      const drag = await browser.tauri.execute(async ({ core }) => {
        const camera = await core.invoke('viewport_replay_input', { batch: { events: [] } });
        const center = Reflect.get(camera ?? {}, 'worldCenter');
        const zoom = Number(Reflect.get(camera ?? {}, 'log2Zoom'));
        if (!Array.isArray(center)) throw new Error('Missing native camera');
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing pointer owner');
        const rect = surface.getBoundingClientRect();
        const x = rect.left + rect.width / 2 + (20 - Number(center[0])) * 2 ** zoom;
        const y = rect.top + rect.height / 2 + (20 - Number(center[1])) * 2 ** zoom;
        for (const [type, dx, dy, buttons] of [
          ['pointerdown', 0, 0, 1],
          ['pointermove', 48, 24, 1],
          ['pointerup', 48, 24, 0],
        ] as const) {
          surface.dispatchEvent(
            new PointerEvent(type, {
              bubbles: true,
              clientX: x + dx,
              clientY: y + dy,
              pointerId: 7,
              button: 0,
              buttons,
            }),
          );
        }
        return { dx: 48 / 2 ** zoom, dy: 24 / 2 ** zoom };
      });
      await browser.waitUntil(
        async () => {
          const doc = await browser.tauri.execute(
            ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
            id,
          );
          return (
            Number(Reflect.get(doc ?? {}, 'revision')) > Number(initial.revision) &&
            Number(Reflect.get(doc ?? {}, 'undoCount')) === Number(initial.undo) + 1
          );
        },
        { timeout: 15000, interval: 50, timeoutMsg: 'Pointer end did not commit exactly one move' },
      );
      await settled();
      const fit = async () => {
        const outcome = await browser.tauri.execute(async ({ core }, boardId) => {
          const doc = await core.invoke('library_board_read', { boardId });
          const result = await core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId, revision: Reflect.get(doc ?? {}, 'revision') },
              target: { type: 'all' },
            },
          });
          return result;
        }, id);
        expect(Reflect.get(outcome ?? {}, 'fitted')).toBe(true);
        await settled();
        return browser.tauri.execute(async ({ core }) =>
          Reflect.get(
            (await core.invoke('viewport_replay_input', { batch: { events: [] } })) ?? {},
            'worldCenter',
          ),
        );
      };
      const moved = await fit();
      if (!Array.isArray(initialCenter) || !Array.isArray(moved))
        throw new Error('Missing canonical fit bounds');
      expect(Number(moved[0]) - Number(initialCenter[0])).toBeCloseTo(drag.dx, 8);
      expect(Number(moved[1]) - Number(initialCenter[1])).toBeCloseTo(drag.dy, 8);
      await settled();
      const historyAction = async (testid: string) => {
        const previous = await browser.tauri.execute(
          async ({ core }, boardId) =>
            Reflect.get((await core.invoke('library_board_read', { boardId })) ?? {}, 'revision'),
          id,
        );
        await $(`[data-testid="${testid}"]`).click();
        await browser.waitUntil(
          async () => {
            const revision = await browser.tauri.execute(
              async ({ core }, boardId) =>
                Reflect.get((await core.invoke('library_board_read', { boardId })) ?? {}, 'revision'),
              id,
            );
            const displayed = await $('[data-testid="board-toolbar"]').getAttribute('data-board-revision');
            if (
              typeof revision !== 'number' ||
              revision <= Number(previous) ||
              displayed !== String(revision)
            )
              return false;
            return browser.tauri.execute(
              async ({ core }, input) => {
                try {
                  await core.invoke('viewport_board_gesture_context', { boardContext: input });
                  return true;
                } catch {
                  return false;
                }
              },
              { boardId: id, revision },
            );
          },
          { timeout: 15000, interval: 50, timeoutMsg: 'Document history receipt/scope did not settle' },
        );
        await settled();
      };
      await historyAction('board-undo');
      expect(await fit()).toEqual(initialCenter);
      await historyAction('board-redo');
      expect(await fit()).toEqual(moved);
      await settled();
      const cancelled = await browser.tauri.execute(async ({ core }, boardId) => {
        const doc = await core.invoke('library_board_read', { boardId });
        const context = await core.invoke('viewport_board_gesture_context', {
          boardContext: { boardId, revision: Reflect.get(doc ?? {}, 'revision') },
        });
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing pointer owner');
        const rect = surface.getBoundingClientRect();
        const interactionId = crypto.randomUUID();
        const x = rect.width / 2;
        const y = rect.height / 2;
        await core.invoke('viewport_board_gesture', {
          payload: { context, interactionId, action: { type: 'begin', x, y, pan: false } },
        });
        await core.invoke('viewport_board_gesture', {
          payload: { context, interactionId, action: { type: 'update', x: x + 80, y: y + 40, dtMs: 16 } },
        });
        await core.invoke('viewport_board_gesture', {
          payload: { context, interactionId, action: { type: 'cancel' } },
        });
        return { context, revision: Reflect.get(doc ?? {}, 'revision') };
      }, id);
      await settled();
      expect(await fit()).toEqual(moved);
      await settled();
      const fixed = await browser.tauri.execute(async ({ core }, boardId) => {
        const doc = await core.invoke('library_board_read', { boardId });
        const snapshot = await core.invoke('viewport_board_snapshot');
        const nodes = Reflect.get(snapshot ?? {}, 'nodeIds');
        if (!Array.isArray(nodes) || nodes.length !== 1) throw new Error('Missing resize occurrence');
        await core.invoke('library_board_apply', {
          payload: {
            boardId,
            expectedRevision: Reflect.get(doc ?? {}, 'revision'),
            operationId: crypto.randomUUID(),
            command: {
              EditNodes: {
                mutations: [
                  {
                    Transform: {
                      id: nodes[0],
                      transform: {
                        rect: { x: 20, y: 20, width: 200, height: 100 },
                        rotation_degrees: 0,
                        crop: null,
                      },
                    },
                  },
                ],
              },
            },
          },
        });
        return nodes[0];
      }, id);
      await $('[data-testid="board-refresh"]').click();
      await browser.waitUntil(
        async () => {
          const revision = await browser.tauri.execute(
            async ({ core }, boardId) =>
              Reflect.get((await core.invoke('library_board_read', { boardId })) ?? {}, 'revision'),
            id,
          );
          return (
            (await $('[data-testid="board-toolbar"]').getAttribute('data-board-revision')) ===
            String(revision)
          );
        },
        { timeout: 15000, interval: 50 },
      );
      await settled();
      const resizeInitial = await fit();
      await browser.waitUntil(
        async () =>
          Reflect.get(
            (await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'))) ?? {},
            'resizeHandles',
          ) === 4,
        { timeout: 15000, interval: 50 },
      );
      const resize = await browser.tauri.execute(async ({ core }, boardId) => {
        const doc = await core.invoke('library_board_read', { boardId });
        const camera = await core.invoke('viewport_replay_input', { batch: { events: [] } });
        const center = Reflect.get(camera ?? {}, 'worldCenter');
        const zoom = Number(Reflect.get(camera ?? {}, 'log2Zoom'));
        if (!Array.isArray(center)) throw new Error('Missing resize camera');
        const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
        if (!(surface instanceof HTMLElement)) throw new Error('Missing resize pointer surface');
        const rect = surface.getBoundingClientRect();
        // Bottom-right grip, with a 2 CSS px grab offset: resizing must not snap it.
        const x = rect.left + rect.width / 2 + (220 - Number(center[0])) * 2 ** zoom + 2;
        const y = rect.top + rect.height / 2 + (120 - Number(center[1])) * 2 ** zoom + 2;
        for (const [type, dx, dy, buttons] of [
          ['pointerdown', 0, 0, 1],
          ['pointermove', 100 * 2 ** zoom, 50 * 2 ** zoom, 1],
          ['pointerup', 100 * 2 ** zoom, 50 * 2 ** zoom, 0],
        ] as const) {
          surface.dispatchEvent(
            new PointerEvent(type, {
              bubbles: true,
              clientX: x + dx,
              clientY: y + dy,
              pointerId: 8,
              button: 0,
              buttons,
            }),
          );
        }
        return { revision: Reflect.get(doc ?? {}, 'revision'), undo: Reflect.get(doc ?? {}, 'undoCount') };
      }, id);
      await browser.waitUntil(
        async () => {
          const doc = await browser.tauri.execute(
            ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
            id,
          );
          return (
            Number(Reflect.get(doc ?? {}, 'revision')) > Number(resize.revision) &&
            Number(Reflect.get(doc ?? {}, 'undoCount')) === Number(resize.undo) + 1
          );
        },
        { timeout: 15000, interval: 50, timeoutMsg: 'Native resize did not commit exactly once' },
      );
      await settled();
      const resized = await fit();
      if (!Array.isArray(resized) || !Array.isArray(resizeInitial))
        throw new Error('Missing resize fit proof');
      expect(Number(resized[0])).toBeCloseTo(170, 7);
      expect(Number(resized[1])).toBeCloseTo(95, 7);
      await historyAction('board-undo');
      expect(await fit()).toEqual(resizeInitial);
      await historyAction('board-redo');
      expect(await fit()).toEqual(resized);
      expect(typeof fixed).toBe('string');
      await settled();
      const sizeStep = async (direction: 'grow' | 'shrink', keyboard = false) => {
        await $(`[data-testid="board-size-${direction}"]`).waitForEnabled();
        const previous = await browser.tauri.execute(
          ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
          id,
        );
        const camera = await browser.tauri.execute(({ core }) =>
          core.invoke('viewport_replay_input', { batch: { events: [] } }),
        );
        if (keyboard) {
          await browser.execute((which) => {
            const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
            if (!(surface instanceof HTMLElement)) throw new Error('Missing keyboard owner');
            surface.focus();
            surface.dispatchEvent(
              new KeyboardEvent('keydown', {
                key: which === 'grow' ? 'ArrowUp' : 'ArrowDown',
                altKey: true,
                shiftKey: true,
                bubbles: true,
                cancelable: true,
              }),
            );
          }, direction);
        } else await $(`[data-testid="board-size-${direction}"]`).click();
        await browser.waitUntil(
          async () => {
            const doc = await browser.tauri.execute(
              ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
              id,
            );
            return (
              Number(Reflect.get(doc ?? {}, 'revision')) ===
                Number(Reflect.get(previous ?? {}, 'revision')) + 1 &&
              Number(Reflect.get(doc ?? {}, 'undoCount')) ===
                Number(Reflect.get(previous ?? {}, 'undoCount')) + 1 &&
              (await $('[data-testid="board-toolbar"]').getAttribute('data-board-revision')) ===
                String(Reflect.get(doc ?? {}, 'revision'))
            );
          },
          { timeout: 15000, interval: 50, timeoutMsg: 'Semantic size step did not commit once' },
        );
        await settled();
        const center = await fit();
        const after = await browser.tauri.execute(({ core }) =>
          core.invoke('viewport_replay_input', { batch: { events: [] } }),
        );
        if (!Array.isArray(center) || !Array.isArray(resized)) throw new Error('Missing centered size proof');
        expect(Number(center[0])).toBeCloseTo(Number(resized[0]), 7);
        expect(Number(center[1])).toBeCloseTo(Number(resized[1]), 7);
        expect(
          Number(Reflect.get(after ?? {}, 'log2Zoom')) - Number(Reflect.get(camera ?? {}, 'log2Zoom')),
        ).toBeCloseTo(-Math.log2(direction === 'grow' ? 1.1 : 0.9), 7);
        await historyAction('board-undo');
        expect(await fit()).toEqual(resized);
      };
      await sizeStep('grow');
      await sizeStep('shrink', true);
      await $('[data-testid="board-size-grow"]').waitForEnabled();
      const beforeLostSize = await browser.tauri.execute(
        ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
        id,
      );
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_e2e_arm_board_commit_failure', { stage: 'presentation' }),
      );
      await $('[data-testid="board-size-grow"]').click();
      await $('[data-testid="board-retry"]').waitForDisplayed();
      await expect($('[data-testid="board-size-shrink"]')).not.toBeEnabled();
      await $('[data-testid="board-retry"]').click();
      await $('[data-testid="board-retry"]').waitForExist({ reverse: true });
      await browser.waitUntil(
        async () => {
          const doc = await browser.tauri.execute(
            ({ core }, boardId) => core.invoke('library_board_read', { boardId }),
            id,
          );
          return (
            Number(Reflect.get(doc ?? {}, 'revision')) ===
              Number(Reflect.get(beforeLostSize ?? {}, 'revision')) + 1 &&
            Number(Reflect.get(doc ?? {}, 'undoCount')) ===
              Number(Reflect.get(beforeLostSize ?? {}, 'undoCount')) + 1
          );
        },
        { timeout: 15000, interval: 50 },
      );
      await settled();
      await fit();
      const recoverFailedReply = async (stage: 'status' | 'presentation') => {
        const recovery = await browser.tauri.execute(
          async ({ core }, input) => {
            const before = await core.invoke('library_board_read', { boardId: input.id });
            const context = await core.invoke('viewport_board_gesture_context', {
              boardContext: { boardId: input.id, revision: Reflect.get(before ?? {}, 'revision') },
            });
            const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
            if (!(surface instanceof HTMLElement)) throw new Error('Missing pointer owner');
            const rect = surface.getBoundingClientRect();
            const interactionId = crypto.randomUUID();
            const x = rect.width / 2;
            const y = rect.height / 2;
            await core.invoke('viewport_board_gesture', {
              payload: { context, interactionId, action: { type: 'begin', x, y, pan: false } },
            });
            await core.invoke('viewport_board_gesture', {
              payload: { context, interactionId, action: { type: 'update', x: x + 16, y: y + 8, dtMs: 16 } },
            });
            await core.invoke('viewport_e2e_arm_board_commit_failure', { stage: input.stage });
            let lost = false;
            try {
              await core.invoke('viewport_board_gesture', {
                payload: { context, interactionId, action: { type: 'end' } },
              });
            } catch {
              lost = true;
            }
            if (!lost) throw new Error('Post-commit failure was not exercised');
            const committed = await core.invoke('library_board_read', { boardId: input.id });
            if (
              Number(Reflect.get(committed ?? {}, 'revision')) !==
              Number(Reflect.get(before ?? {}, 'revision')) + 1
            )
              throw new Error('Expected a durable translation before the failed reply');
            // A cached answer produced before a failing acknowledgement must not
            // allow cancellation, replacement or another write to evict the retry.
            const currentContext = await core.invoke('viewport_board_gesture_context', {
              boardContext: { boardId: input.id, revision: Reflect.get(committed ?? {}, 'revision') },
            });
            await Promise.all(
              [
                {
                  command: 'viewport_board_gesture',
                  arguments: { payload: { context, interactionId, action: { type: 'cancel' } } },
                },
                {
                  command: 'viewport_board_gesture',
                  arguments: {
                    payload: {
                      context: currentContext,
                      interactionId: crypto.randomUUID(),
                      action: { type: 'begin', x, y, pan: false },
                    },
                  },
                },
                {
                  command: 'library_board_apply',
                  arguments: {
                    payload: {
                      boardId: input.id,
                      expectedRevision: Reflect.get(committed ?? {}, 'revision'),
                      operationId: crypto.randomUUID(),
                      command: { Rename: { name: 'Must remain uncommitted' } },
                    },
                  },
                },
              ].map(async (request) => {
                let refused = false;
                try {
                  await core.invoke(request.command, request.arguments);
                } catch {
                  refused = true;
                }
                if (!refused) throw new Error('An unresolved write lost exclusive ownership');
              }),
            );
            if (input.stage === 'status') {
              let refused = false;
              try {
                await core.invoke('viewport_set_scene', {
                  payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
                });
              } catch {
                refused = true;
              }
              if (!refused) throw new Error('Departure discarded an unresolved write');
            }
            const durable = await core.invoke('library_board_read', { boardId: input.id });
            const result = await core.invoke('viewport_board_gesture', {
              payload: { context, interactionId, action: { type: 'end' } },
            });
            const repeated = await core.invoke('viewport_board_gesture', {
              payload: { context, interactionId, action: { type: 'end' } },
            });
            const after = await core.invoke('library_board_read', { boardId: input.id });
            return { before, committed, durable, result, repeated, after };
          },
          { id, stage },
        );
        const receipt = Reflect.get(recovery.result ?? {}, 'document');
        expect(Reflect.get(receipt ?? {}, 'revision')).toBe(Reflect.get(recovery.durable ?? {}, 'revision'));
        expect(Reflect.get(receipt ?? {}, 'committedRevision')).toBe(
          Reflect.get(recovery.committed ?? {}, 'revision'),
        );
        expect(recovery.repeated).toEqual(recovery.result);
        expect(Reflect.get(recovery.after ?? {}, 'revision')).toBe(
          Reflect.get(recovery.durable ?? {}, 'revision'),
        );
        expect(Number(Reflect.get(recovery.after ?? {}, 'undoCount'))).toBe(
          Number(Reflect.get(recovery.before ?? {}, 'undoCount')) + 1,
        );
        expect(Reflect.get(recovery.after ?? {}, 'name')).toBe(Reflect.get(recovery.before ?? {}, 'name'));
        await $('[data-testid="board-refresh"]').click();
        await browser.waitUntil(
          async () => {
            const revision = Number(Reflect.get(recovery.after ?? {}, 'revision'));
            if (
              (await $('[data-testid="board-toolbar"]').getAttribute('data-board-revision')) !==
              String(revision)
            )
              return false;
            return browser.tauri.execute(
              async ({ core }, context) => {
                try {
                  await core.invoke('viewport_board_gesture_context', { boardContext: context });
                  return true;
                } catch {
                  return false;
                }
              },
              { boardId: id, revision },
            );
          },
          { timeout: 15000, interval: 50 },
        );
        await fit();
        await settled();
      };
      await recoverFailedReply('status');
      await recoverFailedReply('presentation');
      await $('[data-testid="board-close"]').click();
      await $('[data-testid="board-toolbar"]').waitForExist({ reverse: true });
      const stale = await browser.tauri.execute(async ({ core }, context) => {
        try {
          await core.invoke('viewport_board_gesture', {
            payload: {
              context,
              interactionId: crypto.randomUUID(),
              action: { type: 'begin', x: 20, y: 20, pan: false },
            },
          });
          return false;
        } catch {
          return true;
        }
      }, cancelled.context);
      expect(stale).toBe(true);
    } finally {
      await browser.tauri.execute(
        async ({ core }, fixture) => {
          if (fixture.id) {
            const doc = await core.invoke('library_board_read', { boardId: fixture.id });
            await core.invoke('library_board_apply', {
              payload: {
                boardId: fixture.id,
                expectedRevision: Reflect.get(doc ?? {}, 'revision'),
                operationId: crypto.randomUUID(),
                command: { SetDeleted: { deleted: true } },
              },
            });
          }
          await Promise.all(
            fixture.roots.map((rootId) => core.invoke('library_remove_chosen_source', { rootId })),
          );
        },
        { id, roots },
      );
      await rm(dir, { recursive: true, force: true });
    }
  });
});
