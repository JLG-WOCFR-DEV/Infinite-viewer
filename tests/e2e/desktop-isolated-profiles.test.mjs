import { access, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { runWithIsolatedDesktopProfiles } from './scripts/desktop-isolated-profiles.mjs';
import { desktopSpecSelection, discoverDesktopSpecs } from './scripts/desktop-specs.mjs';

describe('native desktop profile isolation', () => {
  it('cannot reuse a previous catalogue and cleans a failed scenario before starting the next one', async () => {
    const profiles = [];
    const visited = [];
    const report = await runWithIsolatedDesktopProfiles(['seed', 'consumer'], async (spec, profile) => {
      visited.push(spec);
      await Promise.all(
        profiles.map((previous) => expect(access(previous)).rejects.toMatchObject({ code: 'ENOENT' })),
      );
      profiles.push(profile);
      await expect(readFile(join(profile, 'catalogue'))).rejects.toMatchObject({ code: 'ENOENT' });
      await writeFile(join(profile, 'catalogue'), 'chosen sources from this scenario');
      return { code: spec === 'seed' ? 1 : 0, signal: null, launchFailed: false };
    });
    expect(visited).toEqual(['seed', 'consumer']);
    expect(new Set(profiles).size).toBe(2);
    await Promise.all(
      profiles.map((profile) => expect(access(profile)).rejects.toMatchObject({ code: 'ENOENT' })),
    );
    expect(report.passed).toBe(false);
    expect(report.results.map((result) => result.code)).toEqual([1, 0]);
  });

  it('removes the profile and propagates an unexpected launcher error', async () => {
    let created;
    await expect(
      runWithIsolatedDesktopProfiles(['fails'], async (_spec, profile) => {
        created = profile;
        throw new Error('launcher failed');
      }),
    ).rejects.toThrow('launcher failed');
    await expect(access(created)).rejects.toMatchObject({ code: 'ENOENT' });
  });

  it('discovers ordinary specs, allows an explicit manual case and rejects restart or empty selections', async () => {
    const root = resolve(import.meta.dirname);
    const defaults = await discoverDesktopSpecs(root);
    expect(defaults).toContain('./specs/desktop/source-aggregate-view.e2e.ts');
    expect(
      defaults.some((spec) => /restart-|trash-history|theme-surface|startup-source-intake/u.test(spec)),
    ).toBe(false);
    expect(await discoverDesktopSpecs(root, ['./specs/desktop/theme-surface.e2e.ts'])).toEqual([
      './specs/desktop/theme-surface.e2e.ts',
    ]);
    await expect(discoverDesktopSpecs(root, ['./specs/desktop/restart-persistence.e2e.ts'])).rejects.toThrow(
      'two-process',
    );
    await expect(discoverDesktopSpecs(root, ['./specs/desktop/absent.e2e.ts'])).rejects.toThrow('No desktop');
    await expect(runWithIsolatedDesktopProfiles([], async () => ({ code: 0 }))).rejects.toThrow('No desktop');
  });

  it('removes repeated CLI spec selections before forwarding other WDIO options', () => {
    expect(
      desktopSpecSelection(['--spec', 'one', '--spec=two', '--mochaOpts.grep', 'name'], {
        INFINITE_VIEWER_E2E_SPEC: 'ignored',
      }),
    ).toEqual({ selectors: ['one', 'two'], wdioArgs: ['--mochaOpts.grep', 'name'] });
    expect(desktopSpecSelection([], { INFINITE_VIEWER_E2E_SPEC: 'from-env' }).selectors).toEqual([
      'from-env',
    ]);
    expect(() => desktopSpecSelection(['--spec'], {})).toThrow('--spec requires');
  });
});
