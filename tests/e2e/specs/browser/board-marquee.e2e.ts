import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';
const id = 'd0000000-0000-4000-8000-000000000091';
async function answer(count: number | null) {
  await browser.execute((value) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const set = Reflect.get(bridge ?? {}, 'setBoardGestureAnswer');
    if (typeof set !== 'function') throw new Error('Missing gesture transport fixture');
    Reflect.apply(set, bridge, [value]);
    window.dispatchEvent(new Event('resize'));
  }, count);
  await $('[data-testid="viewport-native-status"]').waitForExist({ reverse: true });
}
async function requests() {
  return browser.execute(() => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const read = Reflect.get(bridge ?? {}, 'getBoardGestureRequests');
    if (typeof read !== 'function') throw new Error('Missing gesture requests');
    const result: unknown = Reflect.apply(read, bridge, []);
    if (!Array.isArray(result)) throw new Error('Invalid gesture requests');
    return result.map((value) => Reflect.get(value ?? {}, 'action'));
  });
}
async function drag(modifier: 'replace' | 'add' | 'toggle', cancel = false) {
  await browser.execute(
    (mode, shouldCancel) => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing native input owner');
      const rect = surface.getBoundingClientRect();
      for (const [type, dx, dy] of [
        ['pointerdown', 20, 20],
        ['pointermove', 120, 90],
      ] as const) {
        surface.dispatchEvent(
          new PointerEvent(type, {
            bubbles: true,
            cancelable: true,
            pointerId: 77,
            button: 0,
            buttons: 1,
            clientX: rect.left + dx,
            clientY: rect.top + dy,
            shiftKey: mode === 'add',
            ctrlKey: mode === 'toggle',
          }),
        );
      }
      if (shouldCancel)
        surface.dispatchEvent(
          new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
        );
      surface.dispatchEvent(
        new PointerEvent('pointerup', {
          bubbles: true,
          pointerId: 77,
          button: 0,
          clientX: rect.left + 130,
          clientY: rect.top + 100,
        }),
      );
      surface.click();
    },
    modifier,
    cancel,
  );
}

describe('Moodboard marquee chrome transport', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await expect($('[data-testid="library-total"]')).toHaveText('0');
    await browser.execute((boardId) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'setBoardDocuments');
      if (typeof set !== 'function') throw new Error('Missing board fixture');
      Reflect.apply(set, bridge, [
        [
          {
            boardId,
            name: 'Marquee transport',
            revision: 7,
            deleted: false,
            nodeCount: 1536,
            undoCount: 5,
            redoCount: 0,
          },
        ],
      ]);
    }, id);
    await $('[data-testid="board-refresh"]').click();
    await $(`[data-testid="board-open-${id}"]`).click();
    await $('[data-testid="board-toolbar"]').waitForDisplayed();
  });
  it('forwards replace/add/toggle and displays a selection-only answer without document writes', async () => {
    const verify = async (mode: 'replace' | 'add' | 'toggle', count: number) => {
      await answer(count);
      await drag(mode);
      await expect($('[data-testid="board-toolbar"]')).toHaveText(
        expect.stringContaining(`${count} ${count === 1 ? 'sélectionné' : 'sélectionnés'}`),
      );
      const actions = await requests();
      expect(Reflect.get(actions[0] ?? {}, 'selectionMode')).toBe(mode);
      expect(Reflect.get(actions.at(-1) ?? {}, 'type')).toBe('end');
      await expect($('[data-testid="board-node-count"]')).toHaveText(
        expect.stringContaining('1536 éléments'),
      );
    };
    await verify('replace', 2);
    await verify('add', 3);
    await verify('toggle', 1);
    const mutation = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const read = Reflect.get(bridge ?? {}, 'getBoardLastRequest');
      if (typeof read !== 'function') throw new Error('Missing mutation witness');
      return Reflect.apply(read, bridge, []);
    });
    expect(mutation).toBeNull();
  });
  it('cancels the active rectangle with Escape and preserves the last accepted selection', async () => {
    await answer(2);
    await drag('replace');
    await expect($('[data-testid="board-toolbar"]')).toHaveText(expect.stringContaining('2 sélectionnés'));
    await answer(0);
    await drag('replace', true);
    await browser.waitUntil(async () => Reflect.get((await requests()).at(-1) ?? {}, 'type') === 'cancel');
    expect((await requests()).some((action) => Reflect.get(action ?? {}, 'type') === 'end')).toBe(false);
    await expect($('[data-testid="board-toolbar"]')).toHaveText(expect.stringContaining('2 sélectionnés'));
  });
});
