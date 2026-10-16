import { spawnSync } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { resolve, relative } from 'node:path';
import { build } from 'vite';

const root = process.cwd();
const desktopRoot = resolve('apps/desktop');
const outputDirectory = resolve('artifacts/validation');
const clean = (value) => value.replaceAll(root, '<workspace>').replaceAll(homedir(), '<home>');
const environmentKeys = ['NODE_ENV', 'VITE_INFINITE_VIEWER_E2E', 'VITE_ATLAS_E2E'];
const previousEnvironment = Object.fromEntries(environmentKeys.map((key) => [key, process.env[key]]));
const report = {
  schemaVersion: 1,
  startedAt: new Date().toISOString(),
  gitSha: spawnSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).stdout.trim(),
  gitDirty: Boolean(spawnSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).stdout.trim()),
  scope: 'Production rejects ambient E2E overrides; explicit E2E mode retains its controls',
  builds: [],
  passed: false,
};
await mkdir(outputDirectory, { recursive: true });
const save = () =>
  writeFile(resolve(outputDirectory, 'production-frontend.json'), `${JSON.stringify(report, null, 2)}\n`);
await save();

try {
  process.env.NODE_ENV = 'production';
  for (const mode of ['production', 'e2e']) {
    const override = mode === 'production' ? '1' : '0';
    process.env.VITE_INFINITE_VIEWER_E2E = override;
    process.env.VITE_ATLAS_E2E = override;
    const started = performance.now();
    // oxlint-disable-next-line eslint/no-await-in-loop -- Compare builds sequentially with one shared, restored environment.
    const result = await build({
      root: desktopRoot,
      configFile: resolve(desktopRoot, 'vite.config.ts'),
      mode,
      logLevel: 'warn',
      build: { write: false },
    });
    const outputs = Array.isArray(result) ? result : [result];
    if (outputs.some((output) => !('output' in output))) throw new Error('Expected a finite Vite build');
    const chunks = outputs.flatMap((output) => output.output).filter((output) => output.type === 'chunk');
    const moduleIds = [...new Set(chunks.flatMap((chunk) => Object.keys(chunk.modules)))];
    const controls = moduleIds
      .filter((id) =>
        /(?:\/src\/(?:e2e-bridge|[^/]*-e2e-adapter|source-query-e2e-registry|source-query-resume-e2e-barrier)\.ts$|\/node_modules\/@wdio\/tauri-plugin\/)/u.test(
          id.replaceAll('\\', '/'),
        ),
      )
      .map((id) => relative(root, id).replaceAll('\\', '/'))
      .toSorted();
    const bridgeGlobal = chunks.some((chunk) => chunk.code.includes('infiniteViewerE2E'));
    const expectedControls = mode === 'e2e';
    const bridgeModule = controls.includes('apps/desktop/src/e2e-bridge.ts');
    const wdioModule = controls.some((id) => id.includes('node_modules/@wdio/tauri-plugin/'));
    const passed =
      chunks.some((chunk) => chunk.isEntry) &&
      (expectedControls
        ? bridgeModule && wdioModule && bridgeGlobal
        : controls.length === 0 && !bridgeGlobal);
    report.builds.push({
      mode,
      override,
      expectedControls,
      durationMs: performance.now() - started,
      chunkCount: chunks.length,
      moduleCount: moduleIds.length,
      javascriptBytes: chunks.reduce((total, chunk) => total + Buffer.byteLength(chunk.code), 0),
      controlModules: controls,
      bridgeGlobal,
      passed,
    });
    // oxlint-disable-next-line eslint/no-await-in-loop -- Persist each independently checked build, including failures.
    await save();
  }
  report.passed = report.builds.length === 2 && report.builds.every((entry) => entry.passed);
} catch (error) {
  report.error = clean(String(error));
} finally {
  for (const key of environmentKeys) {
    if (previousEnvironment[key] === undefined) delete process.env[key];
    else process.env[key] = previousEnvironment[key];
  }
  report.completedAt = new Date().toISOString();
  await save();
}
console.log(JSON.stringify(report, null, 2));
if (!report.passed) process.exitCode = 1;
