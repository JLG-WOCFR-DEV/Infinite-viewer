import { describe, expect, it, vi } from 'vitest';

import { waitForProcessExit } from './scripts/native-process-lifecycle.mjs';

describe('native E2E process lifecycle', () => {
  it('waits until the previous native application has fully exited', async () => {
    const states = [true, true, false];
    const isRunning = vi.fn(() => states.shift() ?? false);
    const wait = vi.fn(async () => undefined);

    await waitForProcessExit(42, { isRunning, wait, pollIntervalMs: 0 });

    expect(isRunning).toHaveBeenCalledTimes(3);
    expect(wait).toHaveBeenCalledTimes(2);
  });

  it('rejects invalid process identifiers before probing the operating system', async () => {
    const isRunning = vi.fn(() => false);

    await expect(waitForProcessExit(0, { isRunning })).rejects.toThrow(/Invalid native E2E process/u);
    expect(isRunning).not.toHaveBeenCalled();
  });
});
