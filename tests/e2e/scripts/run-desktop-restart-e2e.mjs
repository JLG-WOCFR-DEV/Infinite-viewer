import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const e2eRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repositoryRoot = resolve(e2eRoot, '../..');
const wdioCli = resolve(repositoryRoot, 'node_modules/@wdio/cli/bin/wdio.js');
const configPath = resolve(e2eRoot, 'wdio.desktop-restart.conf.ts');

function runPhase(phase, libraryPath, statePath) {
  return new Promise((resolvePhase, rejectPhase) => {
    const child = spawn(process.execPath, [wdioCli, 'run', configPath], {
      cwd: e2eRoot,
      env: {
        ...process.env,
        INFINITE_VIEWER_RESTART_PHASE: phase,
        INFINITE_VIEWER_RESTART_LIBRARY: libraryPath,
        INFINITE_VIEWER_RESTART_STATE: statePath,
      },
      stdio: 'inherit',
    });
    child.once('error', rejectPhase);
    child.once('exit', (code, signal) => {
      if (code === 0) resolvePhase();
      else
        rejectPhase(
          new Error(`Desktop restart ${phase} phase failed: code=${String(code)}, signal=${signal}`),
        );
    });
  });
}

const fixtureRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-restart-'));
const libraryPath = join(fixtureRoot, 'library');
const statePath = join(fixtureRoot, 'state.json');
try {
  await mkdir(libraryPath);
  await writeFile(
    join(libraryPath, 'restart.png'),
    Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    ),
  );
  await runPhase('seed', libraryPath, statePath);
  await runPhase('verify', libraryPath, statePath);
} finally {
  await rm(fixtureRoot, { recursive: true, force: true });
}
