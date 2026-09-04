import { createHash } from 'node:crypto';
import { mkdtemp, mkdir, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { basename, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import process from 'node:process';

const ROOT = resolve(import.meta.dirname, '..');
const OUTPUT_ROOT = join(ROOT, '.cache', 'file-type-runtime');
const MAX_ARCHIVE_BYTES = 128 * 1024 * 1024;

const TARGETS = Object.freeze({
  'aarch64-apple-darwin': {
    archiveName: 'onnxruntime-osx-arm64-1.24.2.tgz',
    archiveSha256: '0af4fa503e8ea285245b47ee42d0a7461b8156a81270857da0c1d4ecf858abde',
    archiveRoot: 'onnxruntime-osx-arm64-1.24.2',
    url: 'https://github.com/microsoft/onnxruntime/releases/download/v1.24.2/onnxruntime-osx-arm64-1.24.2.tgz',
    files: [
      {
        member: 'lib/libonnxruntime.dylib',
        output: 'libonnxruntime.dylib',
        sha256: '87df6f94dd559ea958748adc80fd4c46d91c52bc025771f513291d155539590a',
      },
      {
        member: 'LICENSE',
        output: 'LICENSE.onnxruntime.txt',
        sha256: '2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
      },
      {
        member: 'ThirdPartyNotices.txt',
        output: 'ThirdPartyNotices.onnxruntime.txt',
        sha256: '0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2',
      },
    ],
  },
  'x86_64-unknown-linux-gnu': {
    archiveName: 'onnxruntime-linux-x64-1.24.2.tgz',
    archiveSha256: '43725474ba5663642e17684717946693850e2005efbd724ac72da278fead25e6',
    archiveRoot: 'onnxruntime-linux-x64-1.24.2',
    url: 'https://github.com/microsoft/onnxruntime/releases/download/v1.24.2/onnxruntime-linux-x64-1.24.2.tgz',
    files: [
      {
        member: 'lib/libonnxruntime.so.1.24.2',
        output: 'libonnxruntime.so',
        sha256: 'ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad',
      },
      {
        member: 'LICENSE',
        output: 'LICENSE.onnxruntime.txt',
        sha256: '2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
      },
      {
        member: 'ThirdPartyNotices.txt',
        output: 'ThirdPartyNotices.onnxruntime.txt',
        sha256: '0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2',
      },
    ],
  },
  'x86_64-pc-windows-msvc': {
    archiveName: 'onnxruntime-win-x64-1.24.2.zip',
    archiveSha256: '8e3e9c826375352e29cb2614fe44f3d7a4b0ff7b8028ad7a456af9d949a7e8b0',
    archiveRoot: 'onnxruntime-win-x64-1.24.2',
    url: 'https://github.com/microsoft/onnxruntime/releases/download/v1.24.2/onnxruntime-win-x64-1.24.2.zip',
    files: [
      {
        member: 'lib/onnxruntime.dll',
        output: 'onnxruntime.dll',
        sha256: '114947d633e6844ce3c4b51ef6678f776628571d08a5763859c61642c8dcca9c',
      },
      {
        member: 'lib/onnxruntime_providers_shared.dll',
        output: 'onnxruntime_providers_shared.dll',
        sha256: 'c10763a3764f5c292072533560c341565be64f38fd2807ed5035cd177d3bbb26',
      },
      {
        member: 'LICENSE',
        output: 'LICENSE.onnxruntime.txt',
        sha256: 'c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674',
      },
      {
        member: 'ThirdPartyNotices.txt',
        output: 'ThirdPartyNotices.onnxruntime.txt',
        sha256: 'fb0af774b4d7cffc5b9d046f2aaeade2f37df2f80abf8033c95dfffcc77a8866',
      },
    ],
  },
});

function usage() {
  return [
    'Usage:',
    '  node scripts/provision-file-type-runtime.mjs --target <triple> --archive <path>',
    '  node scripts/provision-file-type-runtime.mjs --target <triple> --download',
    '',
    `Supported targets: ${Object.keys(TARGETS).join(', ')}`,
    'Network access occurs only when --download is explicitly supplied.',
  ].join('\n');
}

function parseArguments(argv) {
  let target;
  let archive;
  let download = false;
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === '--target') {
      target = argv.at(index + 1);
      index += 1;
    } else if (argument === '--archive') {
      archive = argv.at(index + 1);
      index += 1;
    } else if (argument === '--download') {
      download = true;
    } else if (argument === '--help' || argument === '-h') {
      console.log(usage());
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${argument}`);
    }
  }
  if (!(target in TARGETS) || Boolean(archive) === download) {
    throw new Error(usage());
  }
  return { target, archive, download };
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
          throw new Error(`Runtime replacement failed; the previous directory remains under ${backupRoot}`, {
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

async function downloadArchive(definition, directory) {
  const response = await fetch(definition.url, { redirect: 'follow' });
  if (!response.ok || !response.body) {
    throw new Error(`ONNX Runtime download failed with HTTP ${response.status}`);
  }
  const declaredLength = Number(response.headers.get('content-length') ?? 0);
  if (declaredLength > MAX_ARCHIVE_BYTES) {
    throw new Error('ONNX Runtime archive exceeds the local safety limit');
  }
  const chunks = [];
  let total = 0;
  for await (const chunk of response.body) {
    total += chunk.length;
    if (total > MAX_ARCHIVE_BYTES) {
      throw new Error('ONNX Runtime archive exceeds the local safety limit');
    }
    chunks.push(chunk);
  }
  const bytes = Buffer.concat(chunks, total);
  const archive = join(directory, definition.archiveName);
  await writeFile(archive, bytes, { flag: 'wx' });
  return archive;
}

function extractMember(archive, member) {
  const result = spawnSync('tar', ['-xOf', archive, member], {
    encoding: null,
    maxBuffer: MAX_ARCHIVE_BYTES,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  if (result.status !== 0 || !Buffer.isBuffer(result.stdout)) {
    throw new Error(`Unable to extract verified archive member: ${basename(member)}`);
  }
  return result.stdout;
}

async function provision({ target, archive, download }) {
  const definition = TARGETS[target];
  await mkdir(OUTPUT_ROOT, { recursive: true });
  const temporary = await mkdtemp(join(OUTPUT_ROOT, '.provision-'));
  try {
    const archivePath = download ? await downloadArchive(definition, temporary) : resolve(archive);
    const archiveBytes = await readFile(archivePath);
    if (archiveBytes.length > MAX_ARCHIVE_BYTES || sha256(archiveBytes) !== definition.archiveSha256) {
      throw new Error('ONNX Runtime archive hash does not match the pinned release asset');
    }

    const staging = join(temporary, 'staging');
    await mkdir(staging);
    const extractedFiles = definition.files.map((file) => {
      const member = `${definition.archiveRoot}/${file.member}`;
      const bytes = extractMember(archivePath, member);
      if (sha256(bytes) !== file.sha256) {
        throw new Error(`ONNX Runtime member hash does not match: ${file.output}`);
      }
      return { ...file, bytes };
    });
    await Promise.all(
      extractedFiles.map((file) => writeFile(join(staging, file.output), file.bytes, { flag: 'wx' })),
    );
    const manifestFiles = extractedFiles.map((file) => ({
      name: file.output,
      bytes: file.bytes.length,
      sha256: file.sha256,
    }));
    const manifest = {
      schemaVersion: 1,
      component: 'onnxruntime',
      version: '1.24.2',
      target,
      sourceUrl: definition.url,
      archiveSha256: definition.archiveSha256,
      files: manifestFiles,
    };
    await writeFile(join(staging, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`, {
      flag: 'wx',
    });

    const destination = join(OUTPUT_ROOT, target);
    await replaceDirectory(staging, destination, OUTPUT_ROOT);
    console.log(`Provisioned verified ONNX Runtime 1.24.2 for ${target} in ${destination}`);
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

try {
  await provision(parseArguments(process.argv.slice(2)));
} catch (error) {
  console.error(error instanceof Error ? error.message : 'ONNX Runtime provisioning failed');
  process.exitCode = 1;
}
