import { readdir } from 'node:fs/promises';
import { matchesGlob, relative, resolve, sep } from 'node:path';

export const desktopSpecPatterns = ['./specs/desktop/**/*.e2e.ts'];
export const desktopSpecExclusions = [
  './specs/desktop/trash-history.e2e.ts',
  './specs/desktop/restart-*.e2e.ts',
  './specs/desktop/startup-source-intake.e2e.ts',
  './specs/desktop/theme-surface.e2e.ts',
];

export function desktopSpecSelection(args, environment = process.env) {
  const selectors = [];
  const wdioArgs = [];
  for (let index = 0; index < args.length; index += 1) {
    const argument = args[index];
    if (argument === '--spec') {
      const value = args[index + 1];
      if (!value || value.startsWith('--')) throw new Error('--spec requires a desktop spec path or glob.');
      selectors.push(value);
      index += 1;
    } else if (argument.startsWith('--spec=')) {
      const value = argument.slice('--spec='.length);
      if (!value) throw new Error('--spec requires a desktop spec path or glob.');
      selectors.push(value);
    } else {
      wdioArgs.push(argument);
    }
  }
  const configured = environment['INFINITE_VIEWER_E2E_SPEC'];
  if (selectors.length === 0 && configured) selectors.push(configured);
  return { selectors, wdioArgs };
}

export async function discoverDesktopSpecs(e2eRoot, selectors = []) {
  const entries = await readdir(resolve(e2eRoot, 'specs/desktop'), {
    recursive: true,
    withFileTypes: true,
  });
  const patterns = selectors.length > 0 ? selectors : desktopSpecPatterns;
  const paths = entries
    .filter((entry) => entry.isFile() && entry.name.endsWith('.e2e.ts'))
    .map((entry) => `./${relative(e2eRoot, resolve(entry.parentPath, entry.name)).split(sep).join('/')}`)
    .filter((path) => patterns.some((pattern) => matchesGlob(path, pattern)))
    .filter(
      (path) => selectors.length > 0 || !desktopSpecExclusions.some((pattern) => matchesGlob(path, pattern)),
    )
    .toSorted();
  if (paths.some((path) => matchesGlob(path, './specs/desktop/restart-*.e2e.ts'))) {
    throw new Error('Restart scenarios require the two-process restart launcher.');
  }
  if (paths.length === 0) throw new Error('No desktop scenarios matched the requested selection.');
  return paths;
}
