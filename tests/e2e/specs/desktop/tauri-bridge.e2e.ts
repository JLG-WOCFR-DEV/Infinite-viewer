import { expect } from '@wdio/globals';

describe('Infinite Viewer native Tauri bridge', () => {
  it('injects the Tauri core before the React shell becomes interactive', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });

    const bridgeAvailable = await browser.execute(() => {
      const internals = Reflect.get(window, '__TAURI_INTERNALS__');
      return (
        typeof internals === 'object' &&
        internals !== null &&
        typeof Reflect.get(internals, 'invoke') === 'function'
      );
    });

    expect(bridgeAvailable).toBe(true);

    const directBenchmark = await browser.execute(async () => {
      const internals = Reflect.get(window, '__TAURI_INTERNALS__');
      if (typeof internals !== 'object' || internals === null) return null;
      const invoke = Reflect.get(internals, 'invoke');
      if (typeof invoke !== 'function') return null;
      return invoke('viewport_benchmark_snapshot');
    });
    expect(typeof directBenchmark).toBe('object');

    const benchmark = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_benchmark_snapshot'),
    );
    expect(typeof benchmark).toBe('object');
  });
});
