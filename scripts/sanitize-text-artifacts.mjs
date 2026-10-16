import { readdir, readFile, stat, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { extname, relative, resolve, sep } from 'node:path';

const workspaceRoot = process.cwd();
const options = process.argv.slice(2);
if (options.some((option) => option !== '--e2e-only')) {
  throw new Error('Unknown artifact sanitization scope. Expected --e2e-only or no arguments.');
}
const artifactRoots = options.includes('--e2e-only')
  ? [resolve('tests/e2e/artifacts')]
  : [resolve('artifacts'), resolve('tests/e2e/artifacts')];
const textExtensions = new Set(['.css', '.html', '.js', '.json', '.lcov', '.log', '.txt', '.xml']);
const maximumTextBytes = 16 * 1024 * 1024;
let sanitized = 0;
let inspected = 0;

for (const artifactRoot of artifactRoots) {
  if (!existsSync(artifactRoot)) continue;
  // oxlint-disable-next-line no-await-in-loop -- Artifact trees are bounded and writes must be deterministic.
  for (const path of await filesBelow(artifactRoot)) {
    if (!textExtensions.has(extname(path).toLowerCase())) continue;
    // oxlint-disable-next-line no-await-in-loop -- Bounded sequential I/O avoids unbounded coverage-file reads.
    const metadata = await stat(path);
    if (metadata.size > maximumTextBytes) {
      throw new Error(`${relative(workspaceRoot, path)} exceeds the bounded text artifact size`);
    }
    // oxlint-disable-next-line no-await-in-loop -- See bounded sequential traversal above.
    const original = await readFile(path, 'utf8');
    const clean = sanitize(original, extname(path).toLowerCase() === '.xml');
    if (clean !== original) {
      // oxlint-disable-next-line no-await-in-loop -- Preserve deterministic traversal and failure location.
      await writeFile(path, clean);
      sanitized += 1;
    }
    inspected += 1;
  }
}

console.log(`Text artifacts sanitized: ${sanitized} changed, ${inspected} inspected.`);

function sanitize(value, isXml) {
  const workspacePrefix = `${workspaceRoot}${sep}`;
  const workspaceMarker = isXml ? '&lt;workspace&gt;' : '<workspace>';
  const homeMarker = isXml ? '&lt;home&gt;' : '<home>';
  return value
    .replaceAll(workspacePrefix, '')
    .replaceAll(workspaceRoot, workspaceMarker)
    .replaceAll(homedir(), homeMarker)
    .replaceAll(/\/Users\/[^/\s<]+\//g, `${homeMarker}/`)
    .replaceAll(/\/home\/[^/\s<]+\//g, `${homeMarker}/`)
    .replaceAll(/[A-Za-z]:\\Users\\[^\\\s<]+\\/g, `${homeMarker}\\`);
}

async function filesBelow(directory) {
  const results = [];
  const entries = await readdir(directory, { withFileTypes: true });
  for (const entry of entries.toSorted((left, right) => left.name.localeCompare(right.name))) {
    const path = resolve(directory, entry.name);
    if (entry.isDirectory()) {
      // oxlint-disable-next-line no-await-in-loop -- Stable order makes sanitizer output reproducible.
      results.push(...(await filesBelow(path)));
    } else if (entry.isFile()) {
      results.push(path);
    }
  }
  return results;
}
