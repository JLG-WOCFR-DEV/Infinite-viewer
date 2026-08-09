import { readdir, rm } from 'node:fs/promises';
import { resolve } from 'node:path';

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
