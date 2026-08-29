import { readdir, rm } from 'node:fs/promises';
import { resolve } from 'node:path';

export function browserE2EPort(value = process.env.INFINITE_VIEWER_E2E_PORT) {
  if (value === undefined || value === '') return 1420;

  const port = Number(value);
  if (!Number.isInteger(port) || port < 1 || port > 65_535) {
    throw new Error(`INFINITE_VIEWER_E2E_PORT must be an integer between 1 and 65535; received ${value}`);
  }
  return port;
}

export function browserDriverPort(value = process.env.INFINITE_VIEWER_E2E_DRIVER_PORT) {
  if (value === undefined || value === '') {
    throw new Error('INFINITE_VIEWER_E2E_DRIVER_PORT must be provided by the browser E2E launcher');
  }
  return browserE2EPort(value);
}

export function chromeDriverPortFromOutput(output) {
  const match = output.match(/ChromeDriver was started successfully on port (\d+)\./u);
  if (!match) return null;
  const port = Number(match[1]);
  return Number.isInteger(port) && port >= 1 && port <= 65_535 ? port : null;
}

export function browserTestCount(junitReport) {
  const match = junitReport.match(/<testsuites\b[^>]*\btests="(\d+)"/u);
  return match ? Number.parseInt(match[1], 10) : 0;
}

export async function pruneIncompleteChromedriverCache(cacheRoot) {
  const versions = await readdir(cacheRoot, { withFileTypes: true }).catch((error) => {
    if (error?.code === 'ENOENT') return [];
    throw error;
  });

  await Promise.all(
    versions
      .filter((entry) => entry.isDirectory())
      .map(async (entry) => {
        const versionRoot = resolve(cacheRoot, entry.name);
        const contents = await readdir(versionRoot, { recursive: true, withFileTypes: true });
        const hasExecutable = contents.some(
          (item) => item.isFile() && (item.name === 'chromedriver' || item.name === 'chromedriver.exe'),
        );
        if (!hasExecutable) await rm(versionRoot, { recursive: true, force: true });
      }),
  );
}
