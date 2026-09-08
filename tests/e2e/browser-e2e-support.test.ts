import { access, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  browserDriverPort,
  browserE2EPort,
  browserTestCount,
  chromeDriverPortFromOutput,
  junitArtifactFileName,
  junitFileNamesCollide,
  pruneIncompleteChromedriverCache,
  sumBrowserTestCounts,
} from './browser-e2e-support.mjs';
import { chromeCapabilities } from './wdio.browser.conf';

describe('browser E2E support', () => {
  beforeEach(() => {
    vi.stubEnv('INFINITE_VIEWER_E2E_PORT', undefined);
    vi.stubEnv('INFINITE_VIEWER_E2E_DRIVER_PORT', undefined);
  });

  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it('accepts an isolated browser E2E port and rejects invalid overrides', () => {
    expect(browserE2EPort(undefined)).toBe(1420);
    expect(browserE2EPort('31420')).toBe(31_420);
    expect(() => browserE2EPort('0')).toThrow('between 1 and 65535');
    expect(() => browserE2EPort('not-a-port')).toThrow('between 1 and 65535');
  });

  it('reads and validates the configured browser port when no explicit port is supplied', () => {
    vi.stubEnv('INFINITE_VIEWER_E2E_PORT', '15420');
    expect(browserE2EPort()).toBe(15_420);
    expect(browserE2EPort('31420')).toBe(31_420);

    vi.stubEnv('INFINITE_VIEWER_E2E_PORT', '');
    expect(browserE2EPort()).toBe(1420);
    vi.stubEnv('INFINITE_VIEWER_E2E_PORT', '65536');
    expect(() => browserE2EPort()).toThrow('between 1 and 65535');
  });

  it('requires a launcher-provided ChromeDriver port', () => {
    expect(browserDriverPort('61586')).toBe(61_586);
    expect(() => browserDriverPort(undefined)).toThrow('must be provided');
  });

  it('reads the launcher driver port independently from the browser server port', () => {
    vi.stubEnv('INFINITE_VIEWER_E2E_PORT', '15420');
    vi.stubEnv('INFINITE_VIEWER_E2E_DRIVER_PORT', '61586');
    expect(browserDriverPort()).toBe(61_586);
    expect(browserDriverPort('61587')).toBe(61_587);

    vi.stubEnv('INFINITE_VIEWER_E2E_DRIVER_PORT', '');
    expect(() => browserDriverPort()).toThrow('must be provided');
  });

  it('accepts only an explicit successful ChromeDriver startup line', () => {
    expect(
      chromeDriverPortFromOutput(
        'Starting ChromeDriver on port 0\nChromeDriver was started successfully on port 61586.\n',
      ),
    ).toBe(61_586);
    expect(chromeDriverPortFromOutput('Cannot POST /session')).toBeNull();
    expect(chromeDriverPortFromOutput('ChromeDriver was started successfully on port 0.')).toBeNull();
  });

  it('uses the runner Chrome instead of downloading a second browser', () => {
    expect(chromeCapabilities.browserName).toBe('chrome');
    expect(chromeCapabilities.browserVersion).toBeUndefined();
  });

  it('keeps Axe audits on classic WebDriver instead of the incompatible BiDi path', () => {
    expect(chromeCapabilities['wdio:enforceWebDriverClassic']).toBe(true);
  });

  it('requires fresh JUnit evidence containing executed scenarios', () => {
    expect(browserTestCount('<testsuites tests="6" failures="0"></testsuites>')).toBe(6);
    expect(browserTestCount('<testsuites tests="0" failures="0"></testsuites>')).toBe(0);
    expect(browserTestCount('<testsuites></testsuites>')).toBe(0);
  });

  it('writes a unique JUnit file per spec instead of overwriting a shared report', () => {
    const shell = junitArtifactFileName('./specs/browser/shell.e2e.ts', '0-0');
    const theme = junitArtifactFileName('./specs/browser/theme.e2e.ts', '0-0');
    expect(shell).toBe('junit-shell.e2e.ts-0-0.xml');
    expect(theme).toBe('junit-theme.e2e.ts-0-0.xml');
    expect(junitFileNamesCollide([shell, theme])).toBe(false);
    expect(junitFileNamesCollide(['junit.xml', 'junit.xml'])).toBe(true);
    expect(
      sumBrowserTestCounts([
        '<testsuites tests="29" failures="0"></testsuites>',
        '<testsuites tests="4" failures="0"></testsuites>',
      ]),
    ).toBe(33);
    expect(sumBrowserTestCounts(['<testsuites tests="4" failures="0"></testsuites>'])).toBe(4);
  });

  it('removes an interrupted driver download but preserves complete caches', async () => {
    const cacheRoot = await mkdtemp(resolve(tmpdir(), 'infinite-viewer-chromedriver-'));
    const completeRoot = resolve(cacheRoot, 'mac-arm-complete', 'chromedriver-mac-arm64');
    const incompleteRoot = resolve(cacheRoot, 'mac-arm-incomplete', 'chromedriver-mac-arm64');
    await Promise.all([mkdir(completeRoot, { recursive: true }), mkdir(incompleteRoot, { recursive: true })]);
    await writeFile(resolve(completeRoot, 'chromedriver'), 'test executable');

    try {
      await pruneIncompleteChromedriverCache(cacheRoot);
      await expect(access(resolve(cacheRoot, 'mac-arm-complete'))).resolves.toBeUndefined();
      await expect(access(resolve(cacheRoot, 'mac-arm-incomplete'))).rejects.toThrow('ENOENT');
    } finally {
      await rm(cacheRoot, { recursive: true, force: true });
    }
  });
});
