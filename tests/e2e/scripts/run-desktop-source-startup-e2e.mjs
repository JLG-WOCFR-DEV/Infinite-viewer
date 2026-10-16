import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

if (process.platform !== 'darwin') throw new Error('This startup qualification currently targets macOS.');
const directory = await mkdtemp(join(tmpdir(), 'iv-startup-intake-'));
try {
  const paths = [join(directory, 'startup-first'), join(directory, 'startup-second')];
  const bytes = await readFile(
    resolve(import.meta.dirname, '../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png'),
  );
  await Promise.all(paths.map((path) => mkdir(path)));
  await Promise.all(paths.map((path) => writeFile(join(path, 'image.png'), bytes)));
  process.env['INFINITE_VIEWER_E2E_OPEN_PATHS'] = JSON.stringify(paths);
  process.env['INFINITE_VIEWER_E2E_SPEC'] = './specs/desktop/startup-source-intake.e2e.ts';
  await import('./run-desktop-e2e.mjs');
} finally {
  delete process.env['INFINITE_VIEWER_E2E_OPEN_PATHS'];
  await rm(directory, { recursive: true, force: true });
}
