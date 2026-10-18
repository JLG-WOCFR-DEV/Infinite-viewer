import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';
import { showBalancedChrome, chooseViewerOption } from '../../viewer-ui-support';
const id = (index: number) => `d0000000-0000-4000-8000-${String(index).padStart(12, '0')}`;
// Tests logical DOM ownership. The host's French layout maps WebDriver's physical Z to W.
async function logicalUndo(redo = false) {
  await browser.execute((shift) => {
    const target = document.activeElement;
    if (!(target instanceof HTMLElement)) throw new Error('Missing focused keyboard owner');
    const mac = /Mac/u.test(navigator.platform);
    target.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'z',
        code: 'KeyZ',
        metaKey: mac,
        ctrlKey: !mac,
        shiftKey: shift,
        bubbles: true,
        cancelable: true,
      }),
    );
  }, redo);
}
async function documents(rows: unknown[], fail = false) {
  await browser.execute(
    (docs, failure) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const set = Reflect.get(bridge ?? {}, 'setBoardDocuments');
      if (typeof set !== 'function') throw new Error('Missing document fixture');
      Reflect.apply(set, bridge, [docs, failure]);
    },
    rows,
    fail,
  );
  await $('[data-testid="board-refresh"]').click();
  await $('[data-testid="board-create"]').waitForEnabled();
}
const emptyDoc = (index: number) => ({
  boardId: id(index),
  name: `Projet ${index}`,
  revision: 0,
  deleted: false,
  nodeCount: 0,
  undoCount: 0,
  redoCount: 0,
});
async function create(name: string) {
  await $('[data-testid="board-create"]').click();
  await $('[data-testid="board-name"]').setValue(name);
  await $('[data-testid="board-save-name"]').click();
  await $('[data-testid="board-toolbar"]').waitForDisplayed();
}
describe('independent moodboard chrome', () => {
  beforeEach(async () => {
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await documents([]);
  });
  for (const outcome of ['resume', 'revision'] as const) {
    it(`retries the exact checkpoint before the retained rename and handles ${outcome}`, async () => {
      await create('Avant reprise');
      await browser.execute((mode) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const arm = Reflect.get(bridge ?? {}, 'setBoardCheckpointOutcome');
        if (typeof arm !== 'function') throw new Error('Missing checkpoint fixture');
        Reflect.apply(arm, bridge, [mode]);
      }, outcome);
      await $('[data-testid="board-rename"]').click();
      await $('[data-testid="board-name"]').setValue('Après reprise');
      await $('[data-testid="board-save-name"]').click();
      await expect($('[data-testid="board-documents"] [role="alert"]')).toHaveText(
        expect.stringContaining('sauvegarde de la vue'),
      );
      await expect($('[data-testid="board-close"]')).not.toBeEnabled();
      await $('[data-testid="board-retry"]').click();
      await $('[data-testid="board-close"]').waitForEnabled();
      await expect($('[data-testid="board-toolbar"]')).toHaveText(
        expect.stringContaining(outcome === 'resume' ? 'Après reprise' : 'Avant reprise'),
      );
      if (outcome === 'revision')
        await expect($('[data-testid="board-documents"] [role="alert"]')).toHaveText(
          expect.stringContaining('a changé'),
        );
      else await expect($('[data-testid="board-documents"] [role="alert"]')).not.toExist();
      await expect($('[data-testid="board-retry"]')).not.toExist();
      const requests: unknown = await browser.execute(() => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const read = Reflect.get(bridge ?? {}, 'getBoardCheckpointRequests');
        if (typeof read !== 'function') throw new Error('Missing checkpoint request proof');
        return Reflect.apply(read, bridge, []);
      });
      expect(Array.isArray(requests)).toBe(true);
      if (!Array.isArray(requests)) throw new Error('Invalid checkpoint request proof');
      expect(requests).toHaveLength(3);
      expect(requests[2]).toEqual(requests[0]);
      expect(requests[1]).toEqual({ checkpointId: expect.any(String) });
    });
  }
  it('creates, renames, closes and reopens a document while keeping form keyboard ownership', async () => {
    await create('Références été');
    await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
    await expect($('[role="status"]')).toHaveText(expect.stringContaining('Moodboard vide'));
    await $('[data-testid="board-rename"]').click();
    await $('[data-testid="board-name"]').setValue('Architecture');
    await logicalUndo();
    await expect($('[data-testid="board-toolbar"]')).toHaveText(expect.stringContaining('Références été'));
    await $('[data-testid="board-name"]').setValue('Architecture');
    await $('[data-testid="board-save-name"]').click();
    await expect($('[data-testid="board-toolbar"]')).toHaveText(expect.stringContaining('Architecture'));
    const button = await $('[data-testid^="board-open-"]').getAttribute('data-testid');
    await $('[data-testid="board-close"]').click();
    await expect($('[data-testid="board-toolbar"]')).not.toExist();
    await $(`[data-testid="${button}"]`).click();
    await expect($('[data-testid="board-toolbar"]')).toHaveText(expect.stringContaining('Architecture'));
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-documents-dark.png');
  });
  it('adds library selection, preserves it on return and offers document undo/redo shortcuts', async () => {
    await create('Composition');
    await $('[data-testid="board-close"]').click();
    const fixtureAssets = [1, 2].map((index) => ({
      assetId: id(200 + index),
      locationKey: id(100 + index),
      layoutIndex: index - 1,
      rootId: id(300),
      relativePath: `image-${index}.png`,
      fileName: `image-${index}.png`,
      mediaType: 'image/png',
      width: 1200,
      height: 800,
      rating: 0,
      favorite: false,
      label: null,
      missing: false,
      geometryRevision: 0,
      quarterTurns: 0,
      straightenDegrees: 0,
      crop: null,
      canvasRect: null,
      previewCachePath: null,
    }));
    await browser.execute(
      (images, root) => {
        const bridge = Reflect.get(window, 'infiniteViewerE2E');
        const hydrate = Reflect.get(bridge ?? {}, 'hydrateLibrary');
        if (typeof hydrate !== 'function') throw new Error('Missing owned library fixture');
        Reflect.apply(hydrate, bridge, [
          { rootId: root, rootPath: '/synthetic/board-images', total: 2, offset: 0, assets: images },
        ]);
      },
      fixtureAssets,
      id(300),
    );
    await browser.waitUntil(
      () =>
        browser.execute(() => {
          const bridge = Reflect.get(window, 'infiniteViewerE2E');
          const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
          if (typeof get !== 'function') return false;
          const assets: unknown = Reflect.apply(get, bridge, []);
          return Array.isArray(assets) && assets.length >= 2;
        }),
      { timeout: 10_000, timeoutMsg: 'Owned library fixture was not ready for document selection' },
    );
    await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const get = Reflect.get(bridge ?? {}, 'getBrowseAssets');
      const select = Reflect.get(bridge ?? {}, 'selectLocationSet');
      if (typeof get !== 'function' || typeof select !== 'function')
        throw new Error('Missing library fixture');
      const assets: unknown = Reflect.apply(get, bridge, []);
      if (!Array.isArray(assets)) throw new Error('Missing sample images');
      Reflect.apply(select, bridge, [assets.slice(0, 2).map((asset) => Reflect.get(asset, 'locationKey'))]);
    });
    await $('[data-testid^="board-add-"]').waitForDisplayed();
    await $('[data-testid^="board-add-"]').click();
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments');
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing native document interaction surface');
      surface.focus();
      surface.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          code: 'KeyA',
          metaKey: /Mac/u.test(navigator.platform),
          ctrlKey: !/Mac/u.test(navigator.platform),
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 2 sélectionnés');
    await browser.execute(() =>
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          code: 'KeyA',
          metaKey: /Mac/u.test(navigator.platform),
          ctrlKey: !/Mac/u.test(navigator.platform),
          shiftKey: true,
          bubbles: true,
          cancelable: true,
        }),
      ),
    );
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments');
    await $('[data-testid="board-undo"]').waitForEnabled();
    await $('[data-testid="atlas-viewport"] [role="listbox"]').click();
    await logicalUndo();
    await expect($('[data-testid="board-node-count"]')).toHaveText('0 éléments');
    await logicalUndo(true);
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments');
    await $('[data-testid="board-close"]').click();
    const selected = await browser.execute(() => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const get = Reflect.get(bridge ?? {}, 'getSelection');
      if (typeof get !== 'function') throw new Error('Missing selection');
      const selection: unknown = Reflect.apply(get, bridge, []);
      if (!selection || typeof selection !== 'object') throw new Error('Invalid selection');
      return Reflect.get(selection, 'selectedLocationKeys');
    });
    expect(selected).toHaveLength(2);
  });
  it('pages long document lists and recovers a refused read without overflow', async () => {
    await documents(Array.from({ length: 101 }, (_, index) => emptyDoc(index + 1)));
    await expect($(`[data-testid="board-open-${id(100)}"]`)).toExist();
    await expect($(`[data-testid="board-open-${id(101)}"]`)).not.toExist();
    await $('button=Voir la suite').click();
    await expect($(`[data-testid="board-open-${id(101)}"]`)).toExist();
    await documents([], true);
    await expect($('[data-testid="board-documents"] [role="alert"]')).toBeDisplayed();
    await documents([emptyDoc(1)]);
    await expect($('[data-testid="board-documents"] [role="alert"]')).not.toExist();
    await chooseViewerOption('theme-toggle');
    await browser.setWindowSize(800, 600);
    expect(await browser.execute(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await $(`[data-testid="board-open-${id(1)}"]`).click();
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-documents-compact.png');
  });
  it('offers accessible selection size steps and keeps editable and composing keyboard owners intact', async () => {
    await documents([{ ...emptyDoc(1), nodeCount: 2 }]);
    await $(`[data-testid="board-open-${id(1)}"]`).click();
    await $('[data-testid="board-toolbar"]').waitForDisplayed();
    await expect($('[data-testid="board-size-grow"]')).not.toBeEnabled();
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing keyboard owner');
      surface.focus();
      surface.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          metaKey: /Mac/u.test(navigator.platform),
          ctrlKey: !/Mac/u.test(navigator.platform),
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await $('[data-testid="board-size-grow"]').waitForEnabled();
    await expect($('[data-testid="board-size-grow"]')).toHaveAttribute(
      'aria-keyshortcuts',
      'Alt+Shift+ArrowUp',
    );
    await $('[data-testid="board-size-grow"]').click();
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '1');
    await $('[data-testid="board-size-shrink"]').waitForEnabled();
    await browser.execute(() =>
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'ArrowDown',
          altKey: true,
          shiftKey: true,
          bubbles: true,
          cancelable: true,
        }),
      ),
    );
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '2');
    await $('[data-testid="board-undo"]').click();
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '3');
    await $('[data-testid="board-redo"]').click();
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '4');
    // The browser fixture has no native scene-ready callback after document history commands.
    await browser.execute(() => {
      const surface = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(surface instanceof HTMLElement)) throw new Error('Missing keyboard owner');
      surface.focus();
      surface.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          metaKey: /Mac/u.test(navigator.platform),
          ctrlKey: !/Mac/u.test(navigator.platform),
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await $('[data-testid="board-size-grow"]').waitForEnabled();
    await browser.setWindowSize(800, 600);
    const controlsVisible = await browser.execute(() =>
      ['board-size-grow', 'board-size-shrink', 'board-fit-selection'].every((controlId) => {
        const element = document.querySelector(`[data-testid="${controlId}"]`);
        if (!(element instanceof HTMLElement)) return false;
        const bounds = element.getBoundingClientRect();
        return bounds.left >= 0 && bounds.right <= innerWidth;
      }),
    );
    await mkdir('artifacts/browser', { recursive: true });
    await browser.saveScreenshot('artifacts/browser/board-size-controls-compact.png');
    expect(controlsVisible).toBe(true);
    expect(
      await browser.execute(
        () =>
          getComputedStyle(document.querySelector('fieldset[aria-label="Taille de la sélection"]')!)
            .borderLeftWidth,
      ),
    ).toBe('0px');
    const editable = await browser.execute(() => {
      const parent = document.createElement('div');
      parent.contentEditable = 'true';
      parent.tabIndex = 0;
      const child = document.createElement('span');
      child.textContent = 'Draft';
      parent.append(child);
      document.body.append(parent);
      parent.focus();
      const event = new KeyboardEvent('keydown', {
        key: 'ArrowUp',
        altKey: true,
        shiftKey: true,
        bubbles: true,
        cancelable: true,
      });
      child.dispatchEvent(event);
      const consumed = event.defaultPrevented;
      parent.remove();
      return consumed;
    });
    expect(editable).toBe(false);
    const composing = await browser.execute(() => {
      const target = document.querySelector('[data-testid="board-size-grow"]');
      if (!(target instanceof HTMLElement)) throw new Error('Missing command');
      target.focus();
      const event = new KeyboardEvent('keydown', {
        key: 'ArrowUp',
        altKey: true,
        shiftKey: true,
        isComposing: true,
        bubbles: true,
        cancelable: true,
      });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    });
    expect(composing).toBe(false);
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '4');
    await $('[data-testid="board-rename"]').click();
    await $('[data-testid="board-name"]').setValue('Editing');
    await browser.execute(() =>
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'ArrowUp',
          altKey: true,
          shiftKey: true,
          bubbles: true,
          cancelable: true,
        }),
      ),
    );
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '4');
  });
});
