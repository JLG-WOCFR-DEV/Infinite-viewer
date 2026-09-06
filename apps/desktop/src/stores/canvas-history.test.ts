import { describe, expect, it } from 'vitest';

import { applyLocationSet } from './library-selection';
import {
  canvasPositionsMatchingCommitGeneration,
  createCanvasHistory,
  historyPositionsForRedo,
  historyPositionsForUndo,
} from './canvas-history';

const KEY_A = '00000000-0000-4000-8000-00000000000a';
const KEY_B = '00000000-0000-4000-8000-00000000000b';
const KEY_C = '00000000-0000-4000-8000-00000000000c';

function rect(x: number): [number, number, number, number] {
  return [x, 0, 120, 80];
}

describe('canvas history', () => {
  it('undo and redo restore the full neighbour set as one entry', () => {
    const history = createCanvasHistory();
    history.push({
      rootId: KEY_A,
      positions: [
        { locationKey: KEY_A, before: rect(0), after: rect(200) },
        { locationKey: KEY_B, before: rect(144), after: rect(368) },
      ],
    });

    const undone = history.undo();
    expect(undone).not.toBeNull();
    expect(historyPositionsForUndo(undone!).map((position) => position.locationKey)).toEqual([KEY_A, KEY_B]);
    expect(historyPositionsForRedo(history.redo()!).map((position) => position.rect[0])).toEqual([200, 368]);
  });

  it('rolls back a failed persist without overwriting a newer in-flight drag', () => {
    const previous = [
      { locationKey: KEY_A, rect: rect(0) },
      { locationKey: KEY_B, rect: rect(144) },
    ];
    const generations = new Map<string, number>([
      [KEY_A, 2],
      [KEY_B, 1],
    ]);
    const failedCommit = new Map<string, number>([
      [KEY_A, 1],
      [KEY_B, 1],
    ]);
    expect(canvasPositionsMatchingCommitGeneration(previous, generations, failedCommit)).toEqual([
      { locationKey: KEY_B, rect: rect(144) },
    ]);
  });
});

describe('applyLocationSet', () => {
  it('selects lasso identities even when they are outside the loaded page', () => {
    const selected = applyLocationSet(
      {
        assets: [],
        orderedLocationKeys: [KEY_A],
        selectedLocationKey: KEY_A,
        selectedLocationKeys: [KEY_A],
        selectionAnchorLocationKey: KEY_A,
      },
      [KEY_B, KEY_C],
      'replace',
    );
    expect(selected.selectedLocationKeys).toEqual([KEY_B, KEY_C]);
    expect(selected.selectedLocationKey).toBe(KEY_B);
  });
});
