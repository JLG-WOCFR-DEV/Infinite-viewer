import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { spawn } from 'node:child_process';

const pythonExecutable =
  process.env.INFINITE_VIEWER_PYTHON ??
  process.env.ATLAS_PYTHON ??
  (process.platform === 'win32' ? 'python' : 'python3');
const temporaryRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-corpus-bench-'));
const reportPaths = [
  resolve('artifacts/benchmarks/corpus-load.json'),
  resolve('artifacts/benchmarks/corpus-decode.json'),
];

await Promise.all(reportPaths.map((path) => rm(path, { force: true })));

try {
  const loadRoot = join(temporaryRoot, 'load-10k');
  const decodeRoot = join(temporaryRoot, 'decode-range');
  await run(pythonExecutable, [
    'scripts/generate-media-corpus.py',
    '--profile',
    'load-10k',
    '--output',
    loadRoot,
  ]);
  await run(pythonExecutable, [
    'scripts/generate-media-corpus.py',
    '--profile',
    'decode-range',
    '--output',
    decodeRoot,
  ]);
  await runCorpus(loadRoot, reportPaths[0]);
  await runCorpus(decodeRoot, reportPaths[1]);
} finally {
  await rm(temporaryRoot, { recursive: true, force: true });
}

async function runCorpus(corpusRoot, output) {
  await run('cargo', [
    'run',
    '--locked',
    '-p',
    'infinite-viewer-bench',
    '--release',
    '--',
    '--profile',
    'smoke',
    '--scenario',
    'corpus',
    '--corpus-root',
    corpusRoot,
    '--gate',
    '--output',
    output,
  ]);
}

function run(command, arguments_) {
  return new Promise((resolveRun, rejectRun) => {
    const child = spawn(command, arguments_, {
      cwd: process.cwd(),
      env: process.env,
      shell: process.platform === 'win32',
      stdio: 'inherit',
    });
    child.once('error', rejectRun);
    child.once('exit', (code, signal) => {
      if (code === 0) {
        resolveRun();
      } else {
        rejectRun(new Error(`${command} exited with code ${code ?? 'null'} and signal ${signal ?? 'none'}`));
      }
    });
  });
}
