import { readdir, readFile, stat } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { extname, relative, resolve } from 'node:path';

const workspaceRoot = process.cwd();
const artifactRoots = [resolve('artifacts'), resolve('tests/e2e/artifacts')];
const textExtensions = new Set(['.css', '.html', '.js', '.json', '.lcov', '.log', '.txt', '.xml']);
const maximumTextBytes = 16 * 1024 * 1024;
const forbiddenPatterns = new Map([
  ['private key', /-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----/u],
  ['JWT-like token', /\beyJ[A-Za-z0-9_-]{12,}\.[A-Za-z0-9_-]{12,}\.[A-Za-z0-9_-]{12,}\b/u],
  ['macOS user path', /\/Users\/(?!<)[^/\s<]+\//u],
  ['Linux user path', /\/home\/(?!<)[^/\s<]+\//u],
  ['Windows user path', /[A-Za-z]:\\Users\\(?!<)[^\\\s<]+\\/u],
  [
    'credential assignment',
    /(?:access[_-]?token|oauth[_-]?token|client[_-]?secret|password)["'\s:=]{1,8}[A-Za-z0-9_./+=-]{16,}/iu,
  ],
]);
let checked = 0;
let skippedBinary = 0;

for (const artifactRoot of artifactRoots) {
  if (!existsSync(artifactRoot)) continue;
  // oxlint-disable-next-line no-await-in-loop -- Artifact trees are bounded and traversal is deterministic.
  for (const path of await filesBelow(artifactRoot)) {
    if (extname(path).toLowerCase() === '' && path.endsWith('.gitkeep')) continue;
    if (!textExtensions.has(extname(path).toLowerCase())) {
      skippedBinary += 1;
      continue;
    }
    // oxlint-disable-next-line no-await-in-loop -- Sequential reads keep memory bounded.
    const metadata = await stat(path);
    if (metadata.size > maximumTextBytes) {
      throw new Error(`${relative(workspaceRoot, path)} exceeds the bounded text artifact size`);
    }
    // oxlint-disable-next-line no-await-in-loop -- Sequential reads keep memory bounded.
    validateText(path, await readFile(path, 'utf8'));
    checked += 1;
  }
}

console.log(
  `Artifact safety validated: ${checked} text artifacts sanitized; ` +
    `${skippedBinary} binary artifacts excluded from text inspection.`,
);

function validateText(path, text) {
  for (const [literalName, literal] of [
    ['workspace path', workspaceRoot],
    ['home path', homedir()],
  ]) {
    if (literal && text.includes(literal)) {
      throw new Error(`${relative(workspaceRoot, path)} contains an unsanitized ${literalName}`);
    }
  }
  for (const [patternName, pattern] of forbiddenPatterns) {
    if (pattern.test(text)) {
      throw new Error(`${relative(workspaceRoot, path)} contains a ${patternName}`);
    }
  }
  if (extname(path).toLowerCase() === '.json') {
    try {
      JSON.parse(text);
    } catch (error) {
      throw new Error(`${relative(workspaceRoot, path)} is invalid JSON`, { cause: error });
    }
  }
}

async function filesBelow(directory) {
  const results = [];
  const entries = await readdir(directory, { withFileTypes: true });
  for (const entry of entries.toSorted((left, right) => left.name.localeCompare(right.name))) {
    const path = resolve(directory, entry.name);
    if (entry.isDirectory()) {
      // oxlint-disable-next-line no-await-in-loop -- Stable order makes failures reproducible.
      results.push(...(await filesBelow(path)));
    } else if (entry.isFile()) {
      results.push(path);
    }
  }
  return results;
}
