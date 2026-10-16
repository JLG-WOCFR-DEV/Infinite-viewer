import { readdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { discoverRestartSpecs, runRestartSuite } from './scripts/run-desktop-restart-suite.mjs';

describe('native restart suite', () => {
  it('discovers every existing spec that requires a seed and verify phase', async () => {
    const directory = resolve(import.meta.dirname, 'specs/desktop');
    const files = (await readdir(directory)).filter((name) => name.endsWith('.e2e.ts'));
    const sources = await Promise.all(files.map((name) => readFile(resolve(directory, name), 'utf8')));
    const required = files
      .filter((_name, index) => sources[index].includes('INFINITE_VIEWER_RESTART_PHASE'))
      .map((name) => `./specs/desktop/${name}`)
      .toSorted();
    expect(required.length).toBeGreaterThanOrEqual(5);
    expect(await discoverRestartSpecs()).toEqual(required);
  });

  it('keeps a failure red, runs later scenarios once, and never overlaps native processes', async () => {
    const order = [];
    let active = false;
    const run = async (spec) => {
      expect(active).toBe(false);
      active = true;
      order.push(spec);
      await Promise.resolve();
      active = false;
      return { code: spec === 'failed' ? 1 : 0, signal: null, launchFailed: false };
    };
    const report = await runRestartSuite(['passed', 'failed', 'later'], run);
    expect(order).toEqual(['passed', 'failed', 'later']);
    expect(report.passed).toBe(false);
    expect(report.results.map((result) => result.code)).toEqual([0, 1, 0]);
  });

  it('rejects an empty campaign and treats an unstarted process as failure', async () => {
    await expect(runRestartSuite([], async () => ({ code: 0 }))).rejects.toThrow('No two-process');
    const report = await runRestartSuite(['unstarted'], async () => ({
      code: null,
      signal: null,
      launchFailed: true,
    }));
    expect(report.passed).toBe(false);
  });

  it('runs the source restart both normally and across a real refresh, preserving either failure', async () => {
    const source = './specs/desktop/restart-source-query.e2e.ts';
    const calls = [];
    const report = await runRestartSuite([source, 'later'], async (spec, interleaving) => {
      calls.push([spec, interleaving]);
      return { code: interleaving === 'watch-refresh' ? 1 : 0, signal: null, launchFailed: false };
    });
    expect(calls).toEqual([
      [source, null],
      [source, 'watch-refresh'],
      ['later', null],
    ]);
    expect(report.passed).toBe(false);
    expect(report.results.map(({ interleaving, code }) => [interleaving, code])).toEqual([
      [null, 0],
      ['watch-refresh', 1],
      [null, 0],
    ]);
  });
});
