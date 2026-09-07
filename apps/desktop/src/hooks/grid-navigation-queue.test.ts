import { describe, expect, it, vi } from 'vitest';

import { createGridNavigationQueue, type GridNavigationQueueRequest } from './grid-navigation-queue';

const IDS = [
  '00000000-0000-4000-8000-00000000000a',
  '00000000-0000-4000-8000-00000000000b',
  '00000000-0000-4000-8000-00000000000c',
  '00000000-0000-4000-8000-00000000000d',
  '00000000-0000-4000-8000-00000000000e',
] as const;

describe('createGridNavigationQueue', () => {
  it('chains held next keys from the pending identity instead of collapsing to +1', async () => {
    const queue = createGridNavigationQueue();
    const applied: string[] = [];
    const navigateNative = vi.fn<GridNavigationQueueRequest['navigateNative']>(async (payload) => {
      const index = Math.max(
        IDS.findIndex((id) => id === payload.currentItemId),
        0,
      );
      const next = payload.direction === 'next' ? Math.min(index + 1, IDS.length - 1) : index;
      return { itemId: IDS[next]!, index: next, total: IDS.length };
    });
    queue.reset(IDS[0]);
    for (let step = 0; step < 4; step += 1) {
      queue.enqueue({
        direction: 'next',
        selectedLocationKey: IDS[0],
        navigateNative,
        onResult: (result) => {
          applied.push(result.itemId);
        },
        onFallback: () => undefined,
        onError: () => undefined,
      });
    }
    await queue.idle();
    expect(applied).toEqual([IDS[1], IDS[2], IDS[3], IDS[4]]);
    expect(navigateNative.mock.calls.map((call) => call[0]?.currentItemId)).toEqual([
      IDS[0],
      IDS[1],
      IDS[2],
      IDS[3],
    ]);
  });

  it('drops in-flight steps after reset, as if the filter changed during a held key', async () => {
    const queue = createGridNavigationQueue();
    const applied: string[] = [];
    let release!: () => void;
    const blocked = new Promise<void>((resolve) => {
      release = resolve;
    });
    queue.enqueue({
      direction: 'next',
      selectedLocationKey: IDS[0],
      navigateNative: async () => {
        await blocked;
        return { itemId: IDS[1], index: 1, total: IDS.length };
      },
      onResult: (result) => {
        applied.push(result.itemId);
      },
      onFallback: () => undefined,
      onError: () => undefined,
    });
    queue.reset(IDS[0]);
    release();
    await queue.idle();
    expect(applied).toEqual([]);
  });
});
