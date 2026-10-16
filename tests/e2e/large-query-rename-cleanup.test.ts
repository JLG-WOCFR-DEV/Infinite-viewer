import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { withRenameFixtureCleanup } from './rename-fixture-cleanup';

vi.mock('node:fs/promises', () => ({
  mkdir: vi.fn<typeof mkdir>(),
  mkdtemp: vi.fn<typeof mkdtemp>(),
  readFile: vi.fn<typeof readFile>(),
  readdir: vi.fn<typeof readdir>(),
  rm: vi.fn<typeof rm>(),
  writeFile: vi.fn<typeof writeFile>(),
}));
vi.mock('@wdio/globals', async () => ({ expect: (await import('vitest')).expect }));
vi.mock('./viewer-ui-support', () => ({ showBalancedChrome: vi.fn<() => Promise<void>>() }));
vi.mock('./source-query-view-support', () => ({
  decodeSourceQueryView: () => ({ query: { sourceIds: ['first-source', 'second-source'] }, assets: [{}] }),
}));

type Invoke = (command: string, args: { rootId: string }) => Promise<unknown>;
type NativeCallback = (context: { core: { invoke: Invoke } }, args: unknown) => Promise<unknown>;

async function runActualScenario(primary: Error, invoke: Invoke, early = false): Promise<void> {
  let scenario: (() => Promise<void>) | undefined;
  let nativeCalls = 0;
  vi.stubGlobal('describe', (_name: string, register: (this: { timeout: () => void }) => void) => {
    register.call({ timeout: () => {} });
  });
  vi.stubGlobal('it', (_name: string, run: () => Promise<void>) => {
    scenario = run;
  });
  vi.stubGlobal('$', () => ({
    click: async () => {},
    waitForDisplayed: async () => {
      if (early) throw primary;
    },
  }));
  vi.stubGlobal('browser', {
    execute: async () => null,
    waitUntil: async () => {},
    tauri: {
      execute: async (callback: NativeCallback, args: unknown) => {
        nativeCalls += 1;
        if (nativeCalls === 1) return undefined;
        if (nativeCalls === 2) throw primary;
        return callback({ core: { invoke } }, args);
      },
    },
  });
  await import('./specs/desktop/source-query-rename-large-panel.e2e');
  if (!scenario) throw new Error('The actual large rename scenario was not registered');
  return scenario();
}

beforeEach(() => {
  vi.resetModules();
  vi.resetAllMocks();
  vi.mocked(mkdtemp).mockResolvedValue('/test-owned/rename-fixture');
  vi.mocked(mkdir).mockResolvedValue(undefined);
  vi.mocked(writeFile).mockResolvedValue(undefined);
  vi.mocked(rm).mockResolvedValue(undefined);
});
afterEach(() => {
  vi.unstubAllGlobals();
});

describe('large rename scenario failure preservation', () => {
  it('fails a successful scenario when its cleanup fails', async () => {
    const cleanup = new Error('cleanup failed');
    await expect(
      withRenameFixtureCleanup(
        async () => {},
        async () => {
          throw cleanup;
        },
      ),
    ).rejects.toBe(cleanup);
  });

  it('runs cleanup after an undefined rejection and still rejects', async () => {
    const cleanup = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
    await expect(withRenameFixtureCleanup(() => Promise.reject(), cleanup)).rejects.toBeUndefined();
    expect(cleanup).toHaveBeenCalledOnce();
  });

  it('completes only after successful cleanup', async () => {
    const calls: string[] = [];
    await withRenameFixtureCleanup(
      async () => {
        calls.push('scenario');
      },
      async () => {
        calls.push('cleanup');
      },
    );
    expect(calls).toEqual(['scenario', 'cleanup']);
  });

  it('retains the original failure when fixture removal also fails', async () => {
    const primary = new Error('panel did not become ready');
    const cleanup = new Error('fixture removal failed');
    vi.mocked(rm).mockRejectedValue(cleanup);
    await expect(runActualScenario(primary, async () => undefined, true)).rejects.toMatchObject({
      cause: primary,
      errors: [primary, cleanup],
      message: expect.stringContaining(primary.message),
    });
  });

  it('retains native cleanup failures and attempts the remaining source without deleting an unresolved fixture', async () => {
    const primary = new Error('native scenario failed');
    const cleanup = new Error('database is locked');
    const calls: string[] = [];
    const invoke: Invoke = async (command, { rootId }) => {
      calls.push(`${command}:${rootId}`);
      if (rootId === 'first-source') throw cleanup;
      return undefined;
    };
    const failure: unknown = await runActualScenario(primary, invoke).catch((error: unknown) => error);
    expect(failure).toMatchObject({
      cause: primary,
      errors: [primary, expect.objectContaining({ errors: [cleanup] })],
      message: expect.stringContaining(primary.message),
    });
    expect(failure).toHaveProperty('message', expect.stringContaining(cleanup.message));
    expect(calls).toEqual([
      'library_e2e_stop_source_watch:first-source',
      'library_e2e_stop_source_watch:second-source',
      'library_remove_chosen_source:second-source',
    ]);
    expect(rm).not.toHaveBeenCalled();
  });

  it('serializes source cleanup and preserves the unchanged primary error when cleanup succeeds', async () => {
    const primary = new Error('native scenario failed');
    let active = 0;
    let maximumActive = 0;
    const invoke: Invoke = async () => {
      active += 1;
      maximumActive = Math.max(maximumActive, active);
      await Promise.resolve();
      active -= 1;
      return undefined;
    };
    await expect(runActualScenario(primary, invoke)).rejects.toBe(primary);
    expect(maximumActive).toBe(1);
    expect(rm).toHaveBeenCalledExactlyOnceWith('/test-owned/rename-fixture', {
      recursive: true,
      force: true,
    });
  });
});
