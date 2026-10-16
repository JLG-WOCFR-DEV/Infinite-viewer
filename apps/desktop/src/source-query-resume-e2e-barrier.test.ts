import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESUME_BARRIER_TIMEOUT_MS, SourceQueryResumeBarrier } from './source-query-resume-e2e-barrier';

const barriers: SourceQueryResumeBarrier[] = [];
function fixture() {
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
    removeItem: (key: string) => {
      values.delete(key);
    },
  };
  const barrier = new SourceQueryResumeBarrier(storage);
  barriers.push(barrier);
  return { storage, values, barrier };
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((complete) => {
    resolve = complete;
  });
  return { promise, resolve };
}
afterEach(() => {
  for (const barrier of barriers.splice(0)) barrier.dispose();
  vi.useRealTimers();
});

describe('one-shot source resume response barrier', () => {
  it('does not hold ordinary reconciliation or an unarmed resume', async () => {
    const { barrier } = fixture();
    const result = { revision: 7 };
    expect(await barrier.selection(async () => result)).toBe(result);
    expect(await barrier.resume(() => barrier.selection(async () => result))).toBe(result);
    expect(barrier.snapshot().stage).toBe('idle');
    expect(barrier.release()).toBe(false);
  });

  it('consumes the persisted arm and holds exactly one unchanged native response', async () => {
    const { barrier, storage, values } = fixture();
    barrier.arm();
    const restarted = new SourceQueryResumeBarrier(storage);
    barriers.push(restarted);
    const response = { revision: 7, selected: ['opaque-item'] };
    const delivered = vi.fn<(value: typeof response) => void>();
    const pending = restarted.resume(async () => {
      const value = await restarted.selection(async () => response);
      delivered(value);
      expect(await restarted.selection(async () => response)).toBe(response);
      return value;
    });
    await vi.waitFor(() => expect(restarted.snapshot().stage).toBe('waiting'));
    expect(values.size).toBe(0);
    expect(delivered).not.toHaveBeenCalled();
    expect(restarted.release()).toBe(true);
    expect(restarted.release()).toBe(false);
    expect(await pending).toBe(response);
    expect(delivered).toHaveBeenCalledExactlyOnceWith(response);
    expect(restarted.snapshot().stage).toBe('released');
    expect(await restarted.resume(() => restarted.selection(async () => response))).toBe(response);
  });

  it('cannot claim a release before the real response arrives', async () => {
    const { barrier } = fixture();
    const native = deferred<number>();
    barrier.arm();
    const pending = barrier.resume(() => barrier.selection(() => native.promise));
    expect(barrier.snapshot().stage).toBe('resolving');
    expect(barrier.release()).toBe(false);
    native.resolve(9);
    await vi.waitFor(() => expect(barrier.snapshot().stage).toBe('waiting'));
    barrier.release();
    expect(await pending).toBe(9);
  });

  it('does not hold a response arriving after disposal', async () => {
    const { barrier } = fixture();
    const native = deferred<number>();
    barrier.arm();
    const pending = barrier.resume(() => barrier.selection(() => native.promise));
    barrier.dispose();
    native.resolve(4);
    expect(await pending).toBe(4);
    expect(barrier.snapshot().stage).toBe('cancelled');
    expect(barrier.release()).toBe(false);
  });

  it('releases a held response on disposal', async () => {
    const { barrier } = fixture();
    barrier.arm();
    const pending = barrier.resume(() => barrier.selection(async () => 4));
    await vi.waitFor(() => expect(barrier.snapshot().stage).toBe('waiting'));
    barrier.dispose();
    expect(await pending).toBe(4);
    expect(barrier.snapshot().stage).toBe('cancelled');
    expect(barrier.release()).toBe(false);
  });

  it('expires with an observable failure state instead of keeping the app suspended', async () => {
    vi.useFakeTimers();
    const { barrier } = fixture();
    barrier.arm();
    const pending = barrier.resume(() => barrier.selection(async () => 12));
    await Promise.resolve();
    expect(barrier.snapshot().stage).toBe('waiting');
    await vi.advanceTimersByTimeAsync(RESUME_BARRIER_TIMEOUT_MS);
    expect(await pending).toBe(12);
    expect(barrier.snapshot().stage).toBe('expired');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('preserves the native rejection and consumes the arm without hanging', async () => {
    const { barrier, values } = fixture();
    barrier.arm();
    const failure = new Error('native revision changed');
    await expect(barrier.resume(() => barrier.selection(() => Promise.reject(failure)))).rejects.toBe(
      failure,
    );
    expect(values.size).toBe(0);
    expect(barrier.snapshot().stage).toBe('cancelled');
  });

  it('prevents an older completion from releasing a newly armed resume', async () => {
    const { barrier } = fixture();
    const oldNative = deferred<number>();
    barrier.arm();
    const old = barrier.resume(() => barrier.selection(() => oldNative.promise));
    barrier.arm();
    const current = barrier.resume(() => barrier.selection(async () => 2));
    await vi.waitFor(() => expect(barrier.snapshot().stage).toBe('waiting'));
    oldNative.resolve(1);
    expect(await old).toBe(1);
    expect(barrier.snapshot().stage).toBe('waiting');
    barrier.release();
    expect(await current).toBe(2);
  });

  it('lets a newer unarmed resume supersede a held response', async () => {
    const { barrier } = fixture();
    barrier.arm();
    const old = barrier.resume(() => barrier.selection(async () => 1));
    await vi.waitFor(() => expect(barrier.snapshot().stage).toBe('waiting'));
    expect(await barrier.resume(() => barrier.selection(async () => 2))).toBe(2);
    expect(await old).toBe(1);
    expect(barrier.snapshot().stage).toBe('cancelled');
  });
});
