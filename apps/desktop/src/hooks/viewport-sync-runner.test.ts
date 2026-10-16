import type { ViewportSyncResult } from '@infinite-viewer/contracts';
import { describe, expect, it, vi } from 'vitest';

import { createViewportSyncRunner } from './viewport-sync-runner';

const READY: ViewportSyncResult = {
  ready: true,
  backend: 'test',
  adapter: 'test',
  rendererGeneration: 1,
  instanceCount: 1,
  frameIndex: 1,
  lastFrameCpuMs: 0,
};

function deferred() {
  return Promise.withResolvers<ViewportSyncResult>();
}

function setup() {
  const sync = vi.fn<() => Promise<ViewportSyncResult>>().mockResolvedValue(READY);
  const setScene = vi
    .fn<(result: ViewportSyncResult) => Promise<ViewportSyncResult>>()
    .mockResolvedValue(READY);
  const onResult = vi.fn<(result: ViewportSyncResult) => void>();
  const onError = vi.fn<(error: unknown) => void>();
  return {
    sync,
    setScene,
    onResult,
    onError,
    runner: createViewportSyncRunner({ sync, setScene, onResult, onError }),
  };
}

describe('viewport synchronization lifetime', () => {
  it('defers query Photo side effects until the current native scene is accepted', async () => {
    const pending = deferred();
    const readSettings = vi.fn<() => void>();
    const runner = createViewportSyncRunner({
      sync: async () => READY,
      setScene: () => pending.promise,
      onResult: readSettings,
      onError: () => undefined,
    });
    const loading = runner.run();
    await Promise.resolve();
    expect(readSettings).not.toHaveBeenCalled();
    pending.resolve(READY);
    await loading;
    expect(readSettings).toHaveBeenCalledTimes(1);
  });
  it('does not report or retry a superseded scene after a newer scene succeeds', async () => {
    const state = setup();
    const older = deferred();
    state.setScene.mockReturnValueOnce(older.promise);
    const first = state.runner.run();
    await Promise.resolve();
    await state.runner.run();
    older.reject('viewport scene was superseded by a newer request');
    await first;
    expect(state.onError).not.toHaveBeenCalled();
    expect(state.onResult).toHaveBeenCalledExactlyOnceWith(READY);
  });

  it('does not replace a newer renderer state with a late successful scene', async () => {
    const state = setup();
    const older = deferred();
    state.setScene.mockReturnValueOnce(older.promise);
    const first = state.runner.run();
    await Promise.resolve();
    await state.runner.run();
    older.resolve({ ...READY, frameIndex: 0 });
    await first;
    expect(state.onResult).toHaveBeenCalledExactlyOnceWith(READY);
  });

  it('does not submit an older scene when surface synchronization resolves late', async () => {
    const state = setup();
    const older = deferred();
    state.sync.mockReturnValueOnce(older.promise);
    const first = state.runner.run();
    await state.runner.run();
    older.resolve(READY);
    await first;
    expect(state.setScene).toHaveBeenCalledTimes(1);
  });

  it('keeps the current failure visible, including unexpected supersession', async () => {
    const state = setup();
    state.setScene.mockRejectedValueOnce('viewport scene was superseded by a newer request');
    await state.runner.run();
    expect(state.onError).toHaveBeenCalledExactlyOnceWith('viewport scene was superseded by a newer request');
    expect(state.onResult).not.toHaveBeenCalled();
  });

  it('ignores completion after unmount', async () => {
    const state = setup();
    const pending = deferred();
    state.sync.mockReturnValueOnce(pending.promise);
    const task = state.runner.run();
    state.runner.dispose();
    pending.resolve(READY);
    await task;
    expect(state.setScene).not.toHaveBeenCalled();
    expect(state.onResult).not.toHaveBeenCalled();
    expect(state.onError).not.toHaveBeenCalled();
  });
});
