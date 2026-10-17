import { beforeEach, afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { BoardCameraPublication } from '@infinite-viewer/contracts';
import { readBoardCameraPublication, subscribeBoardCameraPublication } from './board-publication-service';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn<typeof invoke>() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn<typeof listen>() }));
const id = 'd0000000-0000-4000-8000-000000000001';
const notice = { boardId: id, previousRevision: 1, revision: 2, selection: null };
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
});
afterEach(() => vi.unstubAllGlobals());
it('decodes both snapshots and events and discards malformed event payloads', async () => {
  vi.mocked(invoke).mockResolvedValue(notice);
  expect(await readBoardCameraPublication()).toEqual(notice);
  const receive = vi.fn<(notice: BoardCameraPublication) => void>();
  const stop = vi.fn<() => void>();
  vi.mocked(listen).mockResolvedValue(stop);
  expect(await subscribeBoardCameraPublication(receive)).toBe(stop);
  const callback = vi.mocked(listen).mock.calls[0]![1];
  callback({ event: 'fixture', id: 1, payload: { ...notice, revision: 100 } });
  callback({ event: 'fixture', id: 1, payload: notice });
  expect(receive).toHaveBeenCalledExactlyOnceWith(notice);
  vi.mocked(invoke).mockResolvedValue({ ...notice, revision: -1 });
  await expect(readBoardCameraPublication()).rejects.toThrow(/./);
});
it('does not invoke native APIs outside Tauri', async () => {
  vi.stubGlobal('window', {});
  expect(await readBoardCameraPublication()).toBeNull();
  (await subscribeBoardCameraPublication(vi.fn<(notice: BoardCameraPublication) => void>()))();
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
});
