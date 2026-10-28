import { expect } from '@wdio/globals';
import { mkdir } from 'node:fs/promises';
import type { BoardSessionStatus } from '@infinite-viewer/contracts';
import { chooseViewerOption, showBalancedChrome } from '../../viewer-ui-support';

const boardId = 'a1000000-0000-4000-8000-000000000001';
const target = {
  boardId,
  installationId: 'a1000000-0000-4000-8000-000000000002',
  checkpointId: 'a1000000-0000-4000-8000-000000000003',
};
const doc = {
  boardId,
  name: 'Références architecture',
  revision: 4,
  deleted: false,
  nodeCount: 2,
  undoCount: 0,
  redoCount: 0,
};
const saved = (sequence: string): BoardSessionStatus => ({
  sequence,
  current: { boardId, installationId: target.installationId, modified: false },
  state: 'saved',
  attempt: { phase: 'confirmed', target },
  failure: null,
  action: null,
});
const rejected = (): BoardSessionStatus => ({
  ...saved('1'),
  state: 'recoveryRequired',
  attempt: { phase: 'rejected', target },
  failure: { ...target, kind: 'rejected', reason: 'revision' },
  action: { kind: 'recover', target },
});
async function fixtureCall(method: string, ...args: unknown[]) {
  return browser.execute(
    (name, parameters) => {
      const bridge = Reflect.get(window, 'infiniteViewerE2E');
      const fn = Reflect.get(bridge ?? {}, name);
      if (typeof fn !== 'function') throw new Error('Missing owned session fixture');
      return Reflect.apply(fn, bridge, parameters);
    },
    method,
    args,
  );
}
async function publish(status: BoardSessionStatus | null) {
  await fixtureCall('setBoardSessionStatus', status);
}
async function finish(status: BoardSessionStatus, count: number, lostReply = false) {
  await fixtureCall('finishBoardSession', status, count, lostReply);
}
async function capture(name: string) {
  await mkdir('artifacts/browser', { recursive: true });
  await browser.saveScreenshot(`artifacts/browser/board-session-${name}.png`);
}
async function selectAllBoard() {
  // Synthetic logical keyboard event checks ownership independently of the host keyboard layout.
  await browser.execute(() =>
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'a',
        code: 'KeyA',
        metaKey: /Mac/u.test(navigator.platform),
        ctrlKey: !/Mac/u.test(navigator.platform),
        bubbles: true,
        cancelable: true,
      }),
    ),
  );
  await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 2 sélectionnés');
}
describe('ordered moodboard session chrome', () => {
  beforeEach(async () => {
    await browser.setWindowSize(1440, 1000);
    await browser.url('/');
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await fixtureCall('setBoardDocuments', [doc]);
    await publish(rejected());
    await $('[data-testid="board-refresh"]').click();
    await $('[data-testid="board-create"]').waitForEnabled();
    await $(`[data-testid="board-open-${boardId}"]`).click();
    await expect($('[data-testid="board-session-label"]')).toHaveText('Vue à récupérer');
    await selectAllBoard();
  });
  it('retains the original failure during recovery and refreshes equal-revision selection without hiding content errors', async () => {
    await fixtureCall('setBoardDocuments', [doc], true);
    await $('[data-testid="board-refresh"]').click();
    const content = $('[data-testid="board-documents"] [role="alert"]');
    await content.waitForDisplayed();
    const contentError = await content.getText();
    await $('[data-testid="board-session-action"]').click();
    await publish({
      ...rejected(),
      sequence: '2',
      state: 'saving',
      attempt: { phase: 'saving', target },
      action: null,
    });
    await expect($('[data-testid="board-session-action"]')).not.toBeEnabled();
    await expect($('[data-testid="board-session-detail"]')).toHaveText('Sauvegarde refusée.');
    await capture('saving-dark');
    const modified: BoardSessionStatus = {
      ...saved('3'),
      state: 'modified',
      current: { ...saved('3').current!, modified: true },
    };
    await finish(modified, 1);
    await expect($('[data-testid="board-session-label"]')).toHaveText('Vue modifiée');
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 1 sélectionné');
    await expect($('[data-testid="board-toolbar"]')).toHaveAttribute('data-board-revision', '4');
    await expect(content).toHaveText(contentError);
    await expect($('[data-testid="board-session-action"]')).not.toExist();
    await expect($('[data-testid="board-session-status"]')).toBeFocused();
    const requests = await fixtureCall('getBoardSessionRequests');
    expect(requests).toEqual([{ kind: 'recover', target }]);
  });
  it('reconciles selection after a lost recovery reply', async () => {
    await $('[data-testid="board-session-action"]').click();
    await finish(saved('2'), 1, true);
    await expect($('[data-testid="board-session-label"]')).toHaveText('Vue enregistrée');
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 1 sélectionné');
    await expect($('[data-testid="board-session-refresh"]')).not.toExist();
  });
  it('does not revive Saved after terminal invalidation during an action', async () => {
    await $('[data-testid="board-session-action"]').click();
    await publish(null);
    await finish(saved('2'), 0);
    await expect($('[data-testid="board-session-label"]')).toHaveText('Statut de sauvegarde indisponible');
    await expect($('[data-testid="board-session-action"]')).not.toExist();
    await expect($('[data-testid="board-session-refresh"]')).not.toExist();
    await expect($('[data-testid="board-node-count"]')).toHaveText('2 éléments · 2 sélectionnés');
  });
  it('keeps recovery visible after leaving the board and fits compact light chrome', async () => {
    await $('[data-testid="board-close"]').click();
    await expect($('[data-testid="board-toolbar"]')).not.toExist();
    await expect($('[data-testid="board-session-label"]')).toHaveText('Vue à récupérer');
    await capture('outside-dark');
    await chooseViewerOption('theme-toggle');
    await $(`[data-testid="board-open-${boardId}"]`).click();
    await selectAllBoard();
    await browser.setWindowSize(800, 600);
    await capture('recovery-light-compact');
    const bounds = await browser.execute(() => {
      const selectors = [
        'board-close',
        'board-session-status',
        'board-session-action',
        'board-fit-selection',
      ];
      return selectors.map((id) => {
        const node = document.querySelector(`[data-testid="${id}"]`)!;
        const rect = node.getBoundingClientRect();
        return {
          id,
          left: rect.left,
          right: rect.right,
          top: rect.top,
          bottom: rect.bottom,
          width: window.innerWidth,
        };
      });
    });
    for (const rect of bounds) {
      expect(rect.left).toBeGreaterThanOrEqual(0);
      expect(rect.right).toBeLessThanOrEqual(rect.width);
    }
    const compact = await browser.execute(() => {
      const toolbar = document.querySelector('[data-testid="board-toolbar"]')!.getBoundingClientRect();
      const title = document.querySelector('[data-testid="board-title"]')!.getBoundingClientRect();
      const session = document.querySelector('[data-testid="board-session-status"]')!.getBoundingClientRect();
      const iconFits = [...document.querySelectorAll('[data-testid="board-toolbar"] button svg')].every(
        (svg) => {
          const icon = svg.getBoundingClientRect();
          const button = svg.closest('button')!.getBoundingClientRect();
          return icon.left >= button.left && icon.right <= button.right;
        },
      );
      return {
        titleWidth: title.width,
        heightFits: session.top >= toolbar.top && session.bottom <= toolbar.bottom,
        iconFits,
      };
    });
    expect(compact.titleWidth).toBeGreaterThan(30);
    expect(compact.heightFits).toBe(true);
    expect(compact.iconFits).toBe(true);
  });
});
