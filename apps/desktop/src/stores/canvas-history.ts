import type { CanvasRect } from '@infinite-viewer/contracts';

const MAX_CANVAS_HISTORY = 50;

export interface CanvasHistoryPosition {
  readonly locationKey: string;
  readonly before: CanvasRect | null;
  readonly after: CanvasRect;
}

export interface CanvasHistoryEntry {
  readonly rootId: string;
  readonly positions: ReadonlyArray<CanvasHistoryPosition>;
}

export interface CanvasHistory {
  readonly push: (entry: CanvasHistoryEntry) => void;
  readonly undo: () => CanvasHistoryEntry | null;
  readonly redo: () => CanvasHistoryEntry | null;
  readonly clear: () => void;
}

export function createCanvasHistory(limit = MAX_CANVAS_HISTORY): CanvasHistory {
  let past: CanvasHistoryEntry[] = [];
  let future: CanvasHistoryEntry[] = [];

  return {
    push(entry) {
      if (entry.positions.length === 0) return;
      past.push(entry);
      if (past.length > limit) past = past.slice(past.length - limit);
      future = [];
    },
    undo() {
      const entry = past.pop();
      if (!entry) return null;
      future.push(entry);
      return entry;
    },
    redo() {
      const entry = future.pop();
      if (!entry) return null;
      past.push(entry);
      return entry;
    },
    clear() {
      past = [];
      future = [];
    },
  };
}

export function historyPositionsForUndo(
  entry: CanvasHistoryEntry,
): ReadonlyArray<{ readonly locationKey: string; readonly rect: CanvasRect }> {
  return entry.positions.flatMap((position) =>
    position.before ? [{ locationKey: position.locationKey, rect: position.before }] : [],
  );
}

export function historyPositionsForRedo(
  entry: CanvasHistoryEntry,
): ReadonlyArray<{ readonly locationKey: string; readonly rect: CanvasRect }> {
  return entry.positions.map((position) => ({
    locationKey: position.locationKey,
    rect: position.after,
  }));
}

export function canvasPositionsMatchingCommitGeneration<T extends { readonly locationKey: string }>(
  positions: ReadonlyArray<T>,
  generations: ReadonlyMap<string, number>,
  commitGenerations: ReadonlyMap<string, number>,
): T[] {
  return positions.filter(
    (position) => generations.get(position.locationKey) === commitGenerations.get(position.locationKey),
  );
}
