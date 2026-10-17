import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { lstat, mkdir, mkdtemp, readFile, readdir, realpath, rename, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, extname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { productionBuildPlan } from './production-build-policy.mjs';

const TARGET = 'aarch64-apple-darwin';
const ROOTS = ['infinite-viewer-desktop', 'infinite-viewer-media-worker', 'atlas-file-type-worker'];
const excludedExtensions = new Set([
  '.rs',
  '.c',
  '.h',
  '.cpp',
  '.hpp',
  '.js',
  '.ts',
  '.py',
  '.go',
  '.o',
  '.a',
  '.so',
  '.dll',
  '.dylib',
  '.png',
  '.jpg',
  '.jpeg',
  '.gif',
  '.webp',
  '.svg',
  '.woff',
  '.woff2',
  '.ttf',
  '.otf',
  '.wasm',
  '.map',
]);
export const noticeDigest = (bytes) => createHash('sha256').update(bytes).digest('hex');

// Bound filesystem concurrency and preserve order for shared content-addressed writes.
async function mapInOrder(items, action) {
  const results = [];
  await items.reduce(
    (queue, item) =>
      queue.then(async () => {
        results.push(await action(item));
      }),
    Promise.resolve(),
  );
  return results;
}

function checked(condition, message) {
  if (!condition) throw new Error(message);
}

function contained(root, name) {
  checked(typeof name === 'string' && name.length > 0 && !isAbsolute(name), 'Notice path must be relative.');
  checked(
    !name.includes('\\') && !name.split('/').some((part) => part === '..' || part === '.' || part === ''),
    'Invalid notice path.',
  );
  const path = resolve(root, name);
  checked(path.startsWith(resolve(root) + sep), 'Notice path escapes its source directory.');
  return path;
}

async function textFile(root, name) {
  const path = contained(root, name);
  const stat = await lstat(path);
  checked(
    stat.isFile() && !stat.isSymbolicLink() && stat.size < 5 * 1024 * 1024,
    'Notice input must be a bounded regular file.',
  );
  checked(
    (await realpath(path)).startsWith((await realpath(root)) + sep),
    'Notice input resolves outside its source directory.',
  );
  const bytes = await readFile(path);
  new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  return bytes;
}

async function jsonFile(root, name) {
  return JSON.parse((await textFile(root, name)).toString('utf8'));
}

export async function verifyNoticeInputs(root) {
  const directory = join(root, 'third_party/distribution-notices');
  const [manifest, availability, embedded] = await Promise.all(
    ['manifest.json', 'source-availability.json', 'embedded-components.json'].map((name) =>
      jsonFile(directory, name),
    ),
  );
  checked(
    [manifest, availability, embedded].every(
      (value) => value.schemaVersion === 1 && typeof value.completeForDistribution === 'boolean',
    ),
    'Unsupported notice manifest.',
  );
  const cargo = noticeDigest(await readFile(join(root, 'Cargo.lock')));
  checked(
    [manifest, availability, embedded].every((value) => value.cargoLockSha256 === cargo),
    'Notice inputs no longer match Cargo.lock.',
  );
  checked(
    manifest.npmLockSha256 === noticeDigest(await readFile(join(root, 'package-lock.json'))),
    'Notice inputs no longer match package-lock.json.',
  );
  checked(
    embedded.rustToolchainFileSha256 === noticeDigest(await readFile(join(root, 'rust-toolchain.toml'))),
    'Notice inputs no longer match the Rust toolchain.',
  );
  const materials = await mapInOrder([...manifest.sources, ...embedded.sources], async (source) => {
    const bytes = await textFile(directory, source.file);
    checked(
      noticeDigest(bytes) === source.sha256 && bytes.length === source.bytes,
      'Pinned notice content changed.',
    );
    const blob = source.expectedBlobSha ?? source.gitBlobSha;
    if (blob)
      checked(
        createHash('sha1').update(`blob ${bytes.length}\0`).update(bytes).digest('hex') === blob,
        'Pinned upstream Git blob changed.',
      );
    return { source, bytes };
  });
  for (const entry of manifest.supplements) {
    checked(
      Array.isArray(entry.sourceIndexes) &&
        entry.sourceIndexes.length > 0 &&
        entry.sourceIndexes.every(
          (index) => Number.isInteger(index) && index >= 0 && index < manifest.sources.length,
        ),
      'Invalid supplemental source reference.',
    );
    checked(Array.isArray(entry.reviewRequired), 'Missing package attribution status.');
    if (entry.selectedLicense !== undefined) {
      const alternatives = typeof entry.license === 'string' ? entry.license.split(' OR ') : [];
      checked(
        alternatives.every((value) => /^[A-Za-z0-9.-]+$/u.test(value)) &&
          alternatives.includes(entry.selectedLicense),
        'Selected license is not a simple declared alternative.',
      );
    }
    checked(
      entry.attributionNotes === undefined ||
        (Array.isArray(entry.attributionNotes) &&
          entry.attributionNotes.every((note) => typeof note === 'string' && note.length > 0)),
      'Invalid package attribution notes.',
    );
    checked(
      entry.distributionRole === undefined || entry.distributionRole === 'build-time-proc-macro',
      'Unsupported distribution role.',
    );
  }
  for (const entry of availability.packages) {
    checked(
      /^[a-zA-Z0-9_-]+$/u.test(entry.name) &&
        /^[a-zA-Z0-9.+_-]+$/u.test(entry.version) &&
        /^[a-f0-9]{64}$/u.test(entry.archiveSha256),
      'Invalid MPL source reference.',
    );
    checked(
      entry.sourceUrl ===
        `https://static.crates.io/crates/${entry.name}/${entry.name}-${entry.version}.crate`,
      'Unexpected MPL source URL.',
    );
  }
  const blockers = [
    ...(!manifest.completeForDistribution ? ['Supplemental attribution review is incomplete.'] : []),
    ...(!availability.completeForDistribution ? ['MPL source availability review is incomplete.'] : []),
    ...(!embedded.completeForDistribution ? ['Embedded component review is incomplete.'] : []),
    ...manifest.supplements.flatMap((entry) =>
      entry.reviewRequired.map((reason) => `${entry.name}@${entry.version}: ${reason}`),
    ),
    ...(manifest.pendingGlobalReview ?? []),
    ...(embedded.remainingReview ?? []),
  ];
  return { directory, manifest, availability, embedded, materials, blockers };
}

export function rustNoticePackages(metadata, names = ROOTS) {
  const nodes = new Map(metadata.resolve.nodes.map((entry) => [entry.id, entry]));
  const packages = new Map(metadata.packages.map((entry) => [entry.id, entry]));
  const pending = names.map((name) => {
    const matches = metadata.packages.filter((entry) => entry.name === name && !entry.source);
    checked(matches.length === 1, `Missing or ambiguous workspace root: ${name}`);
    return matches[0].id;
  });
  const visited = new Set();
  while (pending.length > 0) {
    const id = pending.pop();
    if (visited.has(id)) continue;
    visited.add(id);
    checked(nodes.has(id) && packages.has(id), 'Incomplete Cargo dependency graph.');
    for (const edge of nodes.get(id).deps) {
      if (edge.dep_kinds.some((kind) => kind.kind === null || kind.kind === 'build')) pending.push(edge.pkg);
    }
  }
  return [...visited].map((id) => packages.get(id)).filter((entry) => entry.source);
}

export function supplementalNoticeMetadata(pkg, supplemental) {
  if (!supplemental) return {};
  checked(
    supplemental.name === pkg.name &&
      supplemental.version === pkg.version &&
      supplemental.license === pkg.license,
    'Supplemental package identity differs from installed metadata.',
  );
  if (supplemental.distributionRole === 'build-time-proc-macro')
    checked(
      pkg.targets?.some((target) => target.kind.includes('proc-macro')) &&
        pkg.targets.every((target) =>
          target.kind.every((kind) => ['proc-macro', 'test', 'bench', 'example'].includes(kind)),
        ),
      'Build-time procedural macro classification differs from Cargo targets.',
    );
  return {
    ...(supplemental.selectedLicense ? { selectedLicense: supplemental.selectedLicense } : {}),
    ...(supplemental.distributionRole ? { distributionRole: supplemental.distributionRole } : {}),
    attributionNotes: supplemental.attributionNotes ?? [],
    reviewRequired: supplemental.reviewRequired,
  };
}

function supplementalMaterials(inputs, supplemental) {
  return (supplemental?.sourceIndexes ?? []).map((index) => {
    const { source, bytes } = inputs.materials[index];
    return {
      sourcePath: source.file,
      label: `${source.repo}: ${source.path}`,
      sourceUrl: source.url,
      ...(source.origin ? { origin: source.origin } : {}),
      bytes,
    };
  });
}

export function isNoticePath(name) {
  const parts = name.split('/');
  if (parts.includes('node_modules') || excludedExtensions.has(extname(name).toLowerCase())) return false;
  return (
    /^(?:licen[cs]e|notice|copying|copyright)(?:$|[._-])/iu.test(parts.at(-1)) ||
    parts.slice(0, -1).some((part) => /^(?:licenses?|licences?)$/iu.test(part))
  );
}

export async function packageNoticeFiles(directory, prefix = '') {
  const items = (
    await readdir(prefix ? contained(directory, prefix) : directory, { withFileTypes: true })
  ).toSorted((a, b) => a.name.localeCompare(b.name));
  return (
    await mapInOrder(items, async (item) => {
      if (item.name === 'node_modules' || item.name === '.git') return [];
      const name = prefix ? `${prefix}/${item.name}` : item.name;
      if (item.isDirectory()) return packageNoticeFiles(directory, name);
      return isNoticePath(name) ? [{ sourcePath: name, bytes: await textFile(directory, name) }] : [];
    })
  ).flat();
}

function command(root, program, args) {
  const result = spawnSync(program, args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  checked(
    !result.error && !result.signal && result.status === 0,
    `Notice collection command failed: ${program}`,
  );
  return result.stdout;
}

async function sourceSnapshot(root) {
  const files = command(root, 'git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'])
    .split('\0')
    .filter(Boolean)
    .toSorted();
  const hash = createHash('sha256');
  await mapInOrder(files, async (name) => {
    hash
      .update(name)
      .update('\0')
      .update(await readFile(contained(root, name)))
      .update('\0');
  });
  return {
    gitSha: command(root, 'git', ['rev-parse', 'HEAD']).trim(),
    dirty: Boolean(command(root, 'git', ['status', '--porcelain']).trim()),
    sha256: hash.digest('hex'),
  };
}

async function findNpmPackage(boundary, directory, suffix) {
  checked(
    directory === boundary || directory.startsWith(boundary + sep),
    'An installed production npm dependency has no package metadata.',
  );
  const candidate = suffix ? contained(directory, suffix) : directory;
  try {
    const pkg = await jsonFile(candidate, 'package.json');
    if (pkg.name && pkg.version) return candidate;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  return findNpmPackage(boundary, dirname(directory), suffix);
}

async function productionNpmPackages(root) {
  const { build } = await import('vite');
  const result = await build({
    root: join(root, 'apps/desktop'),
    configFile: join(root, 'apps/desktop/vite.config.ts'),
    mode: 'production',
    logLevel: 'silent',
    build: { write: false, sourcemap: false },
  });
  const modules = new Set(
    (Array.isArray(result) ? result : [result])
      .flatMap((value) => value.output)
      .filter((entry) => entry.type === 'chunk')
      .flatMap((entry) => Object.keys(entry.modules)),
  );
  const pending = await mapInOrder(
    [...modules].filter((id) => id.includes('/node_modules/')),
    (id) => findNpmPackage(join(root, 'node_modules'), dirname(id.split('?')[0])),
  );
  const locked = (await jsonFile(root, 'package-lock.json')).packages;
  const packages = new Map();
  async function visit(directory) {
    if (packages.has(directory)) return;
    const pkg = await jsonFile(directory, 'package.json');
    checked(
      locked[relative(root, directory)]?.version === pkg.version,
      `Installed npm version differs from lockfile: ${pkg.name}`,
    );
    packages.set(directory, { name: pkg.name, version: pkg.version, license: pkg.license, directory });
    const dependencies = await mapInOrder(
      Object.keys({ ...pkg.dependencies, ...pkg.optionalDependencies }),
      (name) => findNpmPackage(root, directory, `node_modules/${name}`),
    );
    await mapInOrder(dependencies, visit);
  }
  await mapInOrder(pending, visit);
  return [...packages.values()];
}

export async function publishNoticeCollection(root, inputs, packages, extras, source, { draft }) {
  const blockers = [...inputs.blockers];
  for (const pkg of packages) {
    if (!pkg.license) blockers.push(`${pkg.name}@${pkg.version}: missing license declaration`);
    if (pkg.materials.length === 0) blockers.push(`${pkg.name}@${pkg.version}: missing notice text`);
  }
  checked(
    draft || blockers.length === 0,
    'Distribution notices are incomplete; use --draft only for review.',
  );
  const parent = join(root, 'artifacts/distribution-notices');
  await mkdir(parent, { recursive: true });
  const temporary = await mkdtemp(join(parent, '.preparing-'));
  try {
    await mkdir(join(temporary, 'texts'));
    const stored = new Map();
    async function store(material) {
      const digest = noticeDigest(material.bytes);
      const suffix = material.sourcePath?.endsWith('.html') ? '.html' : '.txt';
      const file = `texts/${digest}${suffix}`;
      const text = material.bytes.toString('utf8');
      checked(
        !text.includes(root) && !text.includes(homedir()) && !/data:image\/[^;]+;base64/iu.test(text),
        'Notice text contains private paths or inline image bytes.',
      );
      if (!stored.has(file)) {
        await writeFile(join(temporary, file), material.bytes, { flag: 'wx' });
        stored.set(file, digest);
      }
      const { bytes, ...metadata } = material;
      return { ...metadata, file, sha256: digest, bytes: bytes.length };
    }
    const orderedPackages = packages.toSorted((a, b) =>
      `${a.ecosystem}/${a.name}@${a.version}`.localeCompare(`${b.ecosystem}/${b.name}@${b.version}`),
    );
    const entries = await mapInOrder(orderedPackages, async ({ materials, ...pkg }) => ({
      ...pkg,
      files: await mapInOrder(materials, store),
    }));
    const additional = await mapInOrder(extras, store);
    const inventory = {
      schemaVersion: 1,
      target: TARGET,
      source,
      draft,
      completeForDistribution: !draft && blockers.length === 0,
      scope:
        'Conservative Rust normal/build closure and production Vite modules with normal/optional npm dependencies; includes components that may be removed by linking or tree shaking.',
      blockers,
      packages: entries,
      additional,
      sourceAvailability: inputs.availability.packages,
      textFiles: stored.size,
    };
    const lines = [
      '# Infinite Viewer — third-party notices',
      '',
      draft ? '**DRAFT — NOT APPROVED FOR DISTRIBUTION**' : 'Distribution notice collection',
      '',
      inventory.scope,
      '',
      '## Review still required',
      '',
      ...blockers.map((reason) => `- ${reason}`),
      '',
      '## Packages',
      '',
    ];
    for (const pkg of entries) {
      lines.push(
        `### ${pkg.name} ${pkg.version}`,
        '',
        `Declared license: ${pkg.license ?? 'missing'}`,
        '',
        ...(pkg.selectedLicense ? [`Selected license: ${pkg.selectedLicense}`, ''] : []),
        ...(pkg.distributionRole ? [`Distribution role: ${pkg.distributionRole}`, ''] : []),
        ...(pkg.attributionNotes ?? []).flatMap((note) => [note, '']),
        ...pkg.files.map(
          (file) =>
            `- [${file.label ?? file.sourcePath ?? 'Supplemental notice'}](${file.file})` +
            (file.sourceUrl ? ` ([upstream](${file.sourceUrl}))` : '') +
            (file.origin ? ` — ${file.origin}` : ''),
        ),
        '',
      );
    }
    lines.push(
      '## Embedded components and runtime notices',
      '',
      ...additional.map((file) => `- [${file.label ?? file.sourcePath}](${file.file})`),
      '',
      '## MPL source availability',
      '',
      'Source archive references are pinned in the repository. Their recorded verification status is included in inventory.json.',
      '',
      ...inputs.availability.packages.map(
        (pkg) => `- [${pkg.name} ${pkg.version}](${pkg.sourceUrl}) — SHA-256: \`${pkg.archiveSha256}\``,
      ),
      '',
    );
    await writeFile(join(temporary, draft ? 'NOTICE-DRAFT.md' : 'NOTICE.md'), lines.join('\n'), {
      flag: 'wx',
    });
    await writeFile(join(temporary, 'inventory.json'), JSON.stringify(inventory, null, 2) + '\n', {
      flag: 'wx',
    });
    const destination = join(
      parent,
      `${draft ? 'draft' : 'release'}-${temporary.split('.preparing-').at(-1)}`,
    );
    await rename(temporary, destination);
    return { destination, inventory };
  } catch (error) {
    await rm(temporary, { recursive: true, force: true });
    throw error;
  }
}

async function collect(root, draft) {
  productionBuildPlan(root, ['--target', TARGET], process.env);
  const source = await sourceSnapshot(root);
  checked(draft || !source.dirty, 'Distribution notices require a clean Git worktree.');
  const inputs = await verifyNoticeInputs(root);
  checked(
    draft || inputs.blockers.length === 0,
    'Distribution notices are incomplete; use --draft only for review.',
  );
  const metadata = JSON.parse(
    command(root, 'cargo', [
      'metadata',
      '--locked',
      '--offline',
      '--format-version=1',
      '--filter-platform',
      TARGET,
      '--features',
      'atlas-file-type-worker/magika-runtime',
    ]),
  );
  const packages = await mapInOrder(rustNoticePackages(metadata), async (pkg) => {
    const directory = dirname(pkg.manifest_path);
    const materials = await packageNoticeFiles(directory);
    const supplemental = inputs.manifest.supplements.find(
      (entry) => entry.ecosystem === 'rust' && entry.name === pkg.name && entry.version === pkg.version,
    );
    if (supplemental) {
      checked(
        supplemental.license === pkg.license &&
          supplemental.packageManifestSha256 === noticeDigest(await readFile(pkg.manifest_path)),
        'Published Cargo package metadata changed.',
      );
    }
    materials.push(...supplementalMaterials(inputs, supplemental));
    return {
      ecosystem: 'rust',
      name: pkg.name,
      version: pkg.version,
      license: pkg.license,
      ...supplementalNoticeMetadata(pkg, supplemental),
      materials,
    };
  });
  process.env.NODE_ENV = 'production';
  packages.push(
    ...(await mapInOrder(await productionNpmPackages(root), async (pkg) => {
      const materials = await packageNoticeFiles(pkg.directory);
      const supplemental = inputs.manifest.supplements.find(
        (entry) => entry.ecosystem === 'npm' && entry.name === pkg.name && entry.version === pkg.version,
      );
      materials.push(...supplementalMaterials(inputs, supplemental));
      return {
        ecosystem: 'npm',
        name: pkg.name,
        version: pkg.version,
        license: pkg.license,
        ...supplementalNoticeMetadata(pkg, supplemental),
        materials,
      };
    })),
  );
  const stageDirectory = join(root, '.cache/file-type-sidecar', TARGET);
  const stage = await jsonFile(stageDirectory, 'manifest.json');
  const detectorNotices = detectorNoticeEntries(stage, inputs.embedded.magikaModel);
  const extras = inputs.materials
    .slice(inputs.manifest.sources.length)
    .map(({ source: item, bytes }) => ({ label: item.sourcePath, sourcePath: item.file, bytes }));
  extras.push(
    ...(await mapInOrder(detectorNotices, async (item) => {
      const bytes = await textFile(stageDirectory, item.name);
      checked(noticeDigest(bytes) === item.sha256, 'Staged detector notice changed.');
      return { label: item.name, sourcePath: item.name, bytes };
    })),
  );
  extras.push({
    label: 'Infinite Viewer project license',
    sourcePath: 'LICENSE',
    bytes: await textFile(root, 'LICENSE'),
  });
  checked(
    JSON.stringify(await sourceSnapshot(root)) === JSON.stringify(source),
    'Source changed while collecting distribution notices.',
  );
  return publishNoticeCollection(root, inputs, packages, extras, source, { draft });
}

export function detectorNoticeEntries(stage, model) {
  checked(
    stage.schemaVersion === 1 &&
      stage.component === 'infinite-viewer-file-type-sidecar' &&
      stage.target === TARGET &&
      stage.buildProfile === 'release' &&
      stage.onnxRuntime === '1.24.2' &&
      stage.magika === model.packageVersion &&
      stage.model.name === model.model &&
      stage.model.sha256 === model.sha256,
    'Staged detector differs from the reviewed notice inputs.',
  );
  const expected = new Set([
    'LICENSE.onnxruntime.txt',
    'ThirdPartyNotices.onnxruntime.txt',
    'LICENSE.magika.license.txt',
    'LICENSE.ort.license-apache.txt',
    'LICENSE.ort.license-mit.txt',
    'LICENSE.ort-sys.license-apache.txt',
    'LICENSE.ort-sys.license-mit.txt',
  ]);
  const notices = stage.files.filter((entry) => entry.role === 'notice' || entry.role === 'license');
  checked(
    notices.length === expected.size && notices.every((entry) => expected.delete(entry.name)),
    'The detector notice set is incomplete or duplicated.',
  );
  return notices;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = resolve(import.meta.dirname, '..');
  try {
    const args = process.argv.slice(2);
    if (args.length === 1 && args[0] === '--help')
      console.log(
        'Usage: node scripts/collect-macos-notices.mjs [--draft]\nCollect local macOS Apple Silicon notices under artifacts/distribution-notices. No network or app launch.',
      );
    else {
      checked(
        args.length === 0 || (args.length === 1 && args[0] === '--draft'),
        'Only --draft or --help is supported.',
      );
      const result = await collect(root, args[0] === '--draft');
      console.log(
        JSON.stringify({
          directory: relative(root, result.destination),
          packages: result.inventory.packages.length,
          textFiles: result.inventory.textFiles,
          completeForDistribution: result.inventory.completeForDistribution,
        }),
      );
    }
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Notice collection failed.';
    console.error(message.replaceAll(root, '<workspace>').replaceAll(homedir(), '<home>'));
    process.exitCode = 1;
  }
}
