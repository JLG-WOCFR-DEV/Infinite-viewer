import { access, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import {
  browserDriverPort,
  browserE2EPort,
  browserTestCount,
  chromeDriverPortFromOutput,
  pruneIncompleteChromedriverCache,
} from './browser-e2e-support.mjs';
import { chromeCapabilities } from './wdio.browser.conf';

describe('browser E2E support', () => {
  it('accepts an isolated browser E2E port and rejects invalid overrides', () => {
    expect(browserE2EPort(undefined)).toBe(1420);
    expect(browserE2EPort('31420')).toBe(31_420);
    expect(() => browserE2EPort('0')).toThrow('between 1 and 65535');
    expect(() => browserE2EPort('not-a-port')).toThrow('between 1 and 65535');
  });

  it('requires a launcher-provided ChromeDriver port', () => {
    expect(browserDriverPort('61586')).toBe(61_586);
    expect(() => browserDriverPort(undefined)).toThrow('must be provided');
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
