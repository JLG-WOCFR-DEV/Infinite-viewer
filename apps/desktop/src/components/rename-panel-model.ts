const PREVIEW_ROW_HEIGHT = 44;
const PREVIEW_VIEWPORT_HEIGHT = 264;
const PREVIEW_OVERSCAN_ROWS = 5;

export interface RenamePreviewWindow {
  readonly start: number;
  readonly end: number;
  readonly paddingTop: number;
  readonly paddingBottom: number;
}

export function calculateRenamePreviewWindow(
  entryCount: number,
  scrollTop: number,
  viewportHeight = PREVIEW_VIEWPORT_HEIGHT,
): RenamePreviewWindow {
  const boundedCount = Math.max(Math.trunc(entryCount), 0);
  const firstVisible = Math.floor(Math.max(scrollTop, 0) / PREVIEW_ROW_HEIGHT);
  const visibleRows = Math.ceil(Math.max(viewportHeight, 1) / PREVIEW_ROW_HEIGHT);
  const start = Math.max(firstVisible - PREVIEW_OVERSCAN_ROWS, 0);
  const end = Math.min(firstVisible + visibleRows + PREVIEW_OVERSCAN_ROWS, boundedCount);
  return {
    start,
    end,
    paddingTop: start * PREVIEW_ROW_HEIGHT,
    paddingBottom: Math.max((boundedCount - end) * PREVIEW_ROW_HEIGHT, 0),
  };
}

export type RenameEscapeAction = 'ignore' | 'block' | 'close';

export function resolveRenameEscapeAction(
  key: string,
  isComposing: boolean,
  canClose: boolean,
): RenameEscapeAction {
  if (key !== 'Escape' || isComposing) return 'ignore';
  return canClose ? 'close' : 'block';
}
