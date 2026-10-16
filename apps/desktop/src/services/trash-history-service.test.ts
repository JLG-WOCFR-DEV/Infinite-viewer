import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import {
  applyTrashHistoryAction,
  EMPTY_TRASH_HISTORY,
  readTrashHistory,
  setTrashHistoryE2EAdapter,
} from './trash-history-service';
const id = '00000000-0000-4000-8000-000000000001';
beforeEach(() => {
  vi.stubEnv('VITE_INFINITE_VIEWER_E2E', '1');
  vi.stubGlobal('window', {});
});
afterEach(() => {
  setTrashHistoryE2EAdapter(null);
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});
it('does not manufacture recoverable history in a browser without an adapter', async () => {
  expect(await readTrashHistory()).toEqual(EMPTY_TRASH_HISTORY);
  await expect(applyTrashHistoryAction(id, 'restore')).rejects.toThrow(/./);
});
it('validates bounded history and sends only an operation identity and action', async () => {
  const apply = vi.fn<
    (operationId: string, action: string) => Promise<{ applied: boolean; restored: boolean }>
  >(async () => ({ applied: true, restored: true }));
  setTrashHistoryE2EAdapter({ read: async () => ({ ...EMPTY_TRASH_HISTORY, supported: true }), apply });
  expect((await readTrashHistory()).supported).toBe(true);
  expect(await applyTrashHistoryAction(id, 'restore')).toEqual({ applied: true, restored: true });
  expect(apply).toHaveBeenCalledExactlyOnceWith(id, 'restore');
  await expect(applyTrashHistoryAction('invalid', 'restore')).rejects.toThrow(/./);
  expect(apply).toHaveBeenCalledTimes(1);
});
it('rejects malformed IPC pages rather than rendering untrusted operation states', async () => {
  setTrashHistoryE2EAdapter({
    read: async () => ({
      ...EMPTY_TRASH_HISTORY,
      entries: [
        { operationId: id, fileName: 'photo.png', state: 'delete', failureCode: null, updatedAtMs: 0 },
      ],
    }),
    apply: async () => ({ applied: true, restored: false }),
  });
  await expect(readTrashHistory()).rejects.toThrow(/./);
});
it('preserves a refused action as a failed result', async () => {
  setTrashHistoryE2EAdapter({
    read: async () => EMPTY_TRASH_HISTORY,
    apply: async () => ({ applied: false, restored: false }),
  });
  expect(await applyTrashHistoryAction(id, 'recover')).toEqual({ applied: false, restored: false });
});
