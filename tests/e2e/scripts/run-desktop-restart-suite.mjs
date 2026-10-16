import { spawn } from 'node:child_process';
import { mkdir, readdir, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const singleRunner = resolve(e2eRoot, 'scripts/run-desktop-restart-e2e.mjs');
const sourceQuerySpec = './specs/desktop/restart-source-query.e2e.ts';

export async function discoverRestartSpecs() {
  const entries = await readdir(resolve(e2eRoot, 'specs/desktop'), { withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && /^restart-.*\.e2e\.ts$/u.test(entry.name))
    .map((entry) => `./specs/desktop/${entry.name}`)
    .toSorted();
}

function runSingleSpec(spec, interleaving) {
  const env = { ...process.env, INFINITE_VIEWER_RESTART_SPEC: spec };
  delete env.INFINITE_VIEWER_RESUME_INTERLEAVING;
  if (interleaving) env.INFINITE_VIEWER_RESUME_INTERLEAVING = interleaving;
  return new Promise((resolveRun) => {
    const child = spawn(process.execPath, [singleRunner], {
      cwd: e2eRoot,
      env,
      stdio: 'inherit',
    });
    child.once('error', () => resolveRun({ code: null, signal: null, launchFailed: true }));
    child.once('exit', (code, signal) => resolveRun({ code, signal, launchFailed: false }));
  });
}

export async function runRestartSuite(specs, run = runSingleSpec) {
  if (specs.length === 0) throw new Error('No two-process restart scenarios were discovered.');
  const results = [];
  const scenarios = specs.flatMap((spec) =>
    spec === sourceQuerySpec
      ? [
          { spec, interleaving: null },
          { spec, interleaving: 'watch-refresh' },
        ]
      : [{ spec, interleaving: null }],
  );
  for (const { spec, interleaving } of scenarios) {
    // oxlint-disable-next-line no-await-in-loop -- Native restart scenarios own one application bundle and must run serially.
    results.push({ spec, interleaving, ...(await run(spec, interleaving)) });
  }
  return { passed: results.every((result) => result.code === 0 && !result.launchFailed), results };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const startedAt = new Date().toISOString();
  const specs = await discoverRestartSpecs();
  const result = await runRestartSuite(specs);
  const destination = resolve(
    e2eRoot,
    'artifacts/desktop/restart-suite',
    startedAt.replaceAll(/[:.]/gu, '-'),
  );
  await mkdir(destination, { recursive: true });
  await writeFile(
    resolve(destination, 'summary.json'),
    `${JSON.stringify({ startedAt, completedAt: new Date().toISOString(), ...result }, null, 2)}\n`,
    { flag: 'wx' },
  );
  process.exitCode = result.passed ? 0 : 1;
}
