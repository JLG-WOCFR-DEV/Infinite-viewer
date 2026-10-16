import { expect } from '@wdio/globals';
import { showBalancedChrome } from '../../viewer-ui-support';

describe('native startup source intake', () => {
  it('consumes folders supplied before WebView listeners exist and installs the aggregate viewport', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await showBalancedChrome();
    await expect($('[data-testid="library-all-sources"]')).toHaveAttribute('aria-current', 'page');
    await expect($('[data-testid="library-total"]')).toHaveText('2');
    await browser.waitUntil(
      async () => {
        const grid = await browser.tauri.execute(async ({ core }) => core.invoke('viewport_grid_snapshot'));
        return Reflect.get(grid ?? {}, 'total') === 2;
      },
      { timeout: 30_000, timeoutMsg: 'Startup sources did not reach the native viewport' },
    );
    const proof = await browser.tauri.execute(async ({ core }) => ({
      sources: await core.invoke('library_list_chosen_sources'),
      pending: await core.invoke('library_consume_source_intake'),
      grid: await core.invoke('viewport_grid_snapshot'),
    }));
    expect(
      Array.isArray(proof.sources) ? proof.sources.map((source) => Reflect.get(source ?? {}, 'name')) : [],
    ).toEqual(['startup-first', 'startup-second']);
    expect(proof.pending).toBeNull();
    expect(Reflect.get(proof.grid ?? {}, 'total')).toBe(2);
    expect(await $('body').getText()).not.toContain('iv-startup-intake-');
  });
});
