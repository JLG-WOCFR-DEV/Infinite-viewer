import { readdir, readFile } from 'node:fs/promises';
import { matchesGlob, resolve } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';

afterEach(() => vi.unstubAllEnvs());

describe('native desktop spec routing', () => {
  it('keeps every two-process scenario out of the single-process runner', async () => {
    vi.stubEnv('INFINITE_VIEWER_E2E_BINARY', process.execPath);
    vi.stubEnv('INFINITE_VIEWER_E2E_DRIVER_PORT', '49152');
    vi.stubEnv('INFINITE_VIEWER_E2E_SPEC', '');
    const { config } = await import('./wdio.desktop.conf');
    const directory = resolve(import.meta.dirname, 'specs/desktop');
    const names = (await readdir(directory)).filter((name) => name.endsWith('.e2e.ts'));
    const phaseSpecs = (
      await Promise.all(
        names.map(async (name) => ({
          path: `./specs/desktop/${name}`,
          needsPhase: (await readFile(resolve(directory, name), 'utf8')).includes(
            'INFINITE_VIEWER_RESTART_PHASE',
          ),
        })),
      )
    ).filter((spec) => spec.needsPhase);
    expect(phaseSpecs.length).toBeGreaterThanOrEqual(5);
    const accidentalSingleProcessSpecs = phaseSpecs.filter(
      (spec) => !(config.exclude ?? []).some((pattern) => matchesGlob(spec.path, pattern)),
    );
    expect(accidentalSingleProcessSpecs.map((spec) => spec.path)).toEqual([]);
  });
});
