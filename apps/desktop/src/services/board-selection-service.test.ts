import { beforeEach, afterEach, expect, it, vi } from 'vitest';
import { installBoardSelectionE2EAdapter, selectViewportBoard } from './viewport-service';
import type { ViewportBoardSelectionPayload } from '@infinite-viewer/contracts';
const id = 'd0000000-0000-4000-8000-000000000001';
const invoke = vi.fn<(payload: ViewportBoardSelectionPayload) => Promise<unknown>>();
beforeEach(() => {
  vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
  vi.stubGlobal('window', {});
  invoke.mockReset();
  installBoardSelectionE2EAdapter(invoke);
});
afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});
it('validates coordinates before I/O and rejects a foreign selection reply', async () => {
  await expect(
    selectViewportBoard({
      boardContext: { boardId: id, revision: 2 },
      action: { type: 'point', x: Infinity, y: 0, toggle: false },
    }),
  ).rejects.toThrow(/./);
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce({
    boardId: 'd0000000-0000-4000-8000-000000000002',
    revision: 2,
    selectedCount: 2,
    activeNodeId: null,
  });
  await expect(
    selectViewportBoard({ boardContext: { boardId: id, revision: 2 }, action: { type: 'all' } }),
  ).rejects.toThrow(/autre document/);
});
it('accepts a document-wide count without fetching occurrence arrays', async () => {
  invoke.mockResolvedValueOnce({ boardId: id, revision: 2, selectedCount: 50_000, activeNodeId: null });
  expect(
    (await selectViewportBoard({ boardContext: { boardId: id, revision: 2 }, action: { type: 'all' } }))
      .selectedCount,
  ).toBe(50_000);
  expect(invoke).toHaveBeenCalledWith({
    boardContext: { boardId: id, revision: 2 },
    action: { type: 'all' },
  });
});
