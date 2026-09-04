import { createHash } from 'node:crypto';
import { copyFile, lstat, mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import process from 'node:process';

const ROOT = resolve(import.meta.dirname, '..');
const CACHE_ROOT = join(ROOT, '.cache');
const TARGETS = Object.freeze({
  'aarch64-apple-darwin': {
    binaryName: 'atlas-file-type-worker',
    runtimeFiles: {
      'libonnxruntime.dylib': '87df6f94dd559ea958748adc80fd4c46d91c52bc025771f513291d155539590a',
      'LICENSE.onnxruntime.txt': '2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
      'ThirdPartyNotices.onnxruntime.txt': '0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2',
    },
  },
  'x86_64-unknown-linux-gnu': {
    binaryName: 'atlas-file-type-worker',
    runtimeFiles: {
      'libonnxruntime.so': 'ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad',
      'LICENSE.onnxruntime.txt': '2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
      'ThirdPartyNotices.onnxruntime.txt': '0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2',
    },
  },
  'x86_64-pc-windows-msvc': {
    binaryName: 'atlas-file-type-worker.exe',
    runtimeFiles: {
      'onnxruntime.dll': '114947d633e6844ce3c4b51ef6678f776628571d08a5763859c61642c8dcca9c',
      'onnxruntime_providers_shared.dll': 'c10763a3764f5c292072533560c341565be64f38fd2807ed5035cd177d3bbb26',
      'LICENSE.onnxruntime.txt': 'c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674',
      'ThirdPartyNotices.onnxruntime.txt': 'fb0af774b4d7cffc5b9d046f2aaeade2f37df2f80abf8033c95dfffcc77a8866',
    },
  },
});

function usage() {
  return [
    'Usage:',
    '  node scripts/stage-file-type-sidecar.mjs --target <triple>',
    '',
    `Supported targets: ${Object.keys(TARGETS).join(', ')}`,
    'The runtime must already be provisioned under .cache/file-type-runtime/<target>.',
  ].join('\n');
}

function parseArguments(argv) {
  let target;
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === '--target') {
      target = argv.at(index + 1);
      index += 1;
    } else if (argument === '--help' || argument === '-h') {
      console.log(usage());
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${argument}`);
    }
  }
  if (!(target in TARGETS)) {
    throw new Error(usage());
  }
  return { target };
}

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

async function replaceDirectory(prepared, destination, parent) {
  const backupRoot = await mkdtemp(join(parent, '.previous-'));
  const previous = join(backupRoot, 'previous');
  let movedPrevious = false;
  try {
    try {
      await rename(destination, previous);
      movedPrevious = true;
    } catch (error) {
      if (!(error && typeof error === 'object' && error.code === 'ENOENT')) throw error;
    }
    try {
      await rename(prepared, destination);
      movedPrevious = false;
    } catch (error) {
      if (movedPrevious) {
        try {
          await rename(previous, destination);
          movedPrevious = false;
        } catch (rollbackError) {
          throw new Error(`Sidecar replacement failed; the previous directory remains under ${backupRoot}`, {
            cause: rollbackError,
          });
        }
      }
      throw error;
    }
  } finally {
    if (!movedPrevious) await rm(backupRoot, { recursive: true, force: true });
  }
}

async function verifiedRegularFile(path, expectedHash) {
  const metadata = await lstat(path);
  if (!metadata.isFile() || metadata.isSymbolicLink()) {
    throw new Error('File-type sidecar staging accepts regular files only');
  }
  const bytes = await readFile(path);
  const hash = sha256(bytes);
  if (expectedHash && hash !== expectedHash) {
    throw new Error('File-type sidecar runtime hash does not match the pinned artifact');
  }
  return { bytes: bytes.length, sha256: hash };
}

function cargoMetadata() {
  const result = spawnSync(
    'cargo',
    ['metadata', '--offline', '--locked', '--all-features', '--format-version=1'],
    {
      cwd: ROOT,
      encoding: 'utf8',
      maxBuffer: 32 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'pipe'],
    },
  );
  if (result.status !== 0) {
    throw new Error('Unable to build the offline file-type dependency inventory');
  }
  return JSON.parse(result.stdout);
}

function cleanGitSha() {
  const sha = spawnSync('git', ['rev-parse', 'HEAD'], {
    cwd: ROOT,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const status = spawnSync('git', ['status', '--porcelain=v1', '--untracked-files=all'], {
    cwd: ROOT,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const value = sha.stdout.trim();
  if (
    sha.status !== 0 ||
    sha.stderr ||
    status.status !== 0 ||
    status.stderr ||
    status.stdout ||
    !/^[0-9a-f]{40}$/.test(value)
  ) {
    throw new Error('File-type sidecar evidence requires a clean Git worktree');
  }
  return value;
}

function buildReleaseSidecar(target) {
  const before = cleanGitSha();
  const result = spawnSync(
    'cargo',
    [
      'build',
      '--release',
      '--locked',
      '--offline',
      '--target',
      target,
      '-p',
      'atlas-file-type-worker',
      '--features',
      'magika-runtime',
    ],
    {
      cwd: ROOT,
      env: { ...process.env, CARGO_TARGET_DIR: join(ROOT, 'target') },
      encoding: 'utf8',
      maxBuffer: 32 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'pipe'],
    },
  );
  if (result.status !== 0) {
    throw new Error('Unable to build the release file-type sidecar offline');
  }
  const after = cleanGitSha();
  if (after !== before) {
    throw new Error('Git changed while the release file-type sidecar was built');
  }
  return {
    binary: join(ROOT, 'target', target, 'release', TARGETS[target].binaryName),
    gitSha: after,
  };
}

function dependencyInventory(metadata) {
  const worker = metadata.packages.find((entry) => entry.name === 'atlas-file-type-worker');
  if (!worker) {
    throw new Error('File-type worker package is absent from Cargo metadata');
  }
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const packages = new Map(metadata.packages.map((entry) => [entry.id, entry]));
  const pending = [worker.id];
  const visited = new Set();
  while (pending.length > 0) {
    const id = pending.pop();
    if (visited.has(id)) continue;
    visited.add(id);
    const node = nodes.get(id);
    if (node) pending.push(...node.dependencies);
  }
  return [...visited]
    .map((id) => packages.get(id))
    .filter((entry) => entry && entry.source)
    .map((entry) => ({
      name: entry.name,
      version: entry.version,
      license: entry.license,
      source: entry.source,
    }))
    .toSorted((left, right) =>
      `${left.name}@${left.version}`.localeCompare(`${right.name}@${right.version}`),
    );
}

async function copyRegistryLicenses(metadata, staging) {
  const licenses = ['magika', 'ort', 'ort-sys'].flatMap((packageName) => {
    const entry = metadata.packages.find((candidate) => candidate.name === packageName);
    if (!entry) throw new Error(`Required package missing from Cargo metadata: ${packageName}`);
    const packageDirectory = dirname(entry.manifest_path);
    const names = packageName === 'magika' ? ['LICENSE'] : ['LICENSE-APACHE', 'LICENSE-MIT'];
    return names.map((name) => ({
      source: join(packageDirectory, name),
      output: `LICENSE.${packageName}.${name.toLowerCase()}.txt`,
    }));
  });
  return Promise.all(
    licenses.map(async ({ source, output }) => {
      const destination = join(staging, output);
      await copyFile(source, destination);
      const evidence = await verifiedRegularFile(destination);
      return { name: output, ...evidence };
    }),
  );
}

async function stage({ target }) {
  const definition = TARGETS[target];
  const { binary, gitSha } = buildReleaseSidecar(target);
  const runtimeDirectory = join(CACHE_ROOT, 'file-type-runtime', target);
  const outputRoot = join(CACHE_ROOT, 'file-type-sidecar');
  await mkdir(outputRoot, { recursive: true });
  const temporary = await mkdtemp(join(outputRoot, '.stage-'));
  try {
    const staging = join(temporary, 'staging');
    await mkdir(staging);
    const files = [];

    const binaryEvidence = await verifiedRegularFile(binary);
    await copyFile(binary, join(staging, definition.binaryName));
    files.push({ name: definition.binaryName, role: 'sidecar', ...binaryEvidence });

    const runtimeFiles = await Promise.all(
      Object.entries(definition.runtimeFiles).map(async ([name, expectedHash]) => {
        const source = join(runtimeDirectory, name);
        const evidence = await verifiedRegularFile(source, expectedHash);
        await copyFile(source, join(staging, name));
        return {
          name,
          role: name.startsWith('LICENSE') || name.startsWith('ThirdParty') ? 'notice' : 'runtime',
          ...evidence,
        };
      }),
    );
    files.push(...runtimeFiles);

    const metadata = cargoMetadata();
    const licenses = await copyRegistryLicenses(metadata, staging);
    files.push(...licenses.map((entry) => ({ ...entry, role: 'license' })));
    const manifest = {
      schemaVersion: 1,
      component: 'infinite-viewer-file-type-sidecar',
      target,
      sourceGitSha: gitSha,
      buildProfile: 'release',
      magika: '1.1.0',
      onnxRuntime: '1.24.2',
      model: {
        name: 'standard_v3_3',
        sha256: 'fe2d2eb49c5f88a9e0a6c048e15d6ffdf86235519c2afc535044de433169ec8c',
      },
      files: files.toSorted((left, right) => left.name.localeCompare(right.name)),
      rustDependencies: dependencyInventory(metadata),
    };
    await writeFile(join(staging, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`, {
      flag: 'wx',
    });

    const destination = join(outputRoot, target);
    await replaceDirectory(staging, destination, outputRoot);
    console.log(`Staged verified file-type sidecar for ${target} in ${destination}`);
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

try {
  await stage(parseArguments(process.argv.slice(2)));
} catch (error) {
  console.error(error instanceof Error ? error.message : 'File-type sidecar staging failed');
  process.exitCode = 1;
}
